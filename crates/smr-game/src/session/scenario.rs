//! Host-only scenario contracts. No VM, transport, clock, or renderer in callbacks.
use super::Game;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use smr_protocol::{Fingerprint, MAX_RULES, Objective, Scenario};

/// A batch is ordered within a single committed change. IDs for track and stations
/// live for one host epoch. Persist scenario keys, never these transient handles.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    ScenarioStarted,
    MatchStarted,
    TrainPurchased { company: u8, train: u64 },
    TrainSold { company: u8, train: u64 },
    StationUpgraded { company: u8, station: u64 },
    TrackRemoved { company: u8, rail: u64 },
    ShareTraded { company: u8, issuer: u8, bought: bool },
    CalendarChanged { year: u32, month: u32 },
    Delivered { company: u8, train: u64, good: u32, station: u64 },
    TrackBuilt { company: u8, rail: u64 },
    StationBuilt { company: u8, station: u64 },
    IndustryBuilt { company: u8, kind: u32, city: u32 },
    Eliminated { company: u8 },
    Finished { winners: Vec<u8> },
}

/// A scoped read-only view of the same post-commit state for every rule.
/// Adapters copy just the fields their API exports. The borrow cannot survive a callback.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub year: u32,
    pub month: u32,
    pub companies: usize,
    pub world: &'a crate::world::World,
}
impl<'a> From<&'a Game> for View<'a> {
    fn from(g: &'a Game) -> Self {
        Self { year: g.calendar.year, month: g.calendar.month, companies: g.players.len(), world: &g.world }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub id: String,
    pub version: u32,
    pub config: Value,
    pub content_hash: Fingerprint,
}

/// Complete replacement of one namespace. A missing veto releases only this rule's lock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub private: serde_json::Map<String, Value>,
    pub blocked_industries: Vec<u32>,
    pub objective: Option<Objective>,
}

pub trait Rule {
    fn identity(&self) -> Identity;
    fn decide(&self, view: View<'_>, events: &[Event], previous: &Decision) -> Result<Decision>;
    /// Check saved semantics without replaying start, deliveries or other effects.
    fn validate_restore(&self, view: View<'_>, saved: &Decision) -> Result<()>;
    /// None defers to the ordinary last-survivor / net-worth rules.
    fn victory(&self, _view: View<'_>, _decision: &Decision) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

pub type Rules = Vec<Box<dyn Rule>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    identity: Identity,
    decision: Decision,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    format: u32,
    entries: Vec<Entry>,
}

fn record(value: &serde_json::Map<String, Value>) -> Result<()> {
    fn visit(m: &serde_json::Map<String, Value>, depth: u8, budget: &mut usize) -> Result<()> {
        ensure!(depth <= 16, "Scenario state too deep");
        for (key, v) in m {
            let bytes = match v {
                Value::Bool(_) | Value::Number(_) => 8,
                Value::String(s) => s.len(),
                Value::Object(child) => {
                    visit(child, depth + 1, budget)?;
                    0
                }
                _ => anyhow::bail!("Expected scenario data record"),
            };
            *budget = budget.checked_sub(32 + key.len() + bytes).ok_or_else(|| anyhow::anyhow!("Scenario record too large"))?;
        }
        Ok(())
    }
    visit(value, 1, &mut (128 * 1024))?;
    ensure!(serde_json::to_vec(value)?.len() <= 128 * 1024, "Encoded scenario record too large");
    Ok(())
}

impl Decision {
    fn validate(&self, view: View<'_>) -> Result<()> {
        record(&self.private)?;
        if let Some(o) = &self.objective {
            o.validate(view.companies)?;
        }
        ensure!(
            self.blocked_industries.len() <= 4096
                && self.blocked_industries.windows(2).all(|p| p[0] < p[1])
                && self.blocked_industries.iter().all(|&k| view.world.industry_types.get(k as usize).is_some_and(|t| t.in_city)),
            "Invalid industry restrictions"
        );
        Ok(())
    }
}

impl Saved {
    pub(crate) fn allows(&self, kind: u32) -> bool {
        self.entries.iter().all(|e| e.decision.blocked_industries.binary_search(&kind).is_err())
    }

    fn public<'a>(decisions: impl Iterator<Item = &'a Decision>, companies: usize) -> Result<Scenario> {
        let mut public = Scenario::default();
        for d in decisions {
            public.blocked_industries.extend_from_slice(&d.blocked_industries);
            public.objectives.extend(d.objective.iter().cloned());
        }
        public.blocked_industries.sort_unstable();
        public.blocked_industries.dedup();
        public.validate(companies)?;
        Ok(public)
    }

    pub(super) fn attach(g: &mut Game, rules: &Rules, resume: bool) -> Result<Scenario> {
        ensure!(rules.len() <= MAX_RULES, "Too many scenario rules");
        if rules.is_empty() {
            ensure!(g.scenario_rules.is_none(), "Checkpoint requires host scenario rules");
            return Ok(Scenario::default());
        }
        let view = View::from(&*g);
        let mut entries = Vec::<Entry>::new();
        for rule in rules {
            let identity = rule.identity();
            ensure!(
                (1..=64).contains(&identity.id.len())
                    && identity.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && identity.version != 0
                    && entries.iter().all(|e| e.identity.id != identity.id),
                "Invalid or duplicate rule identity"
            );
            record(identity.config.as_object().ok_or_else(|| anyhow::anyhow!("Expected configuration record"))?)?;
            entries.push(Entry { identity, decision: Decision::default() });
        }
        if resume {
            let Some(saved) = &g.scenario_rules else { anyhow::bail!("Unscripted checkpoint requires default rules") };
            ensure!(
                saved.format == 1 && saved.entries.iter().map(|e| &e.identity).eq(entries.iter().map(|e| &e.identity)),
                "Checkpoint rule identity, configuration or version mismatch"
            );
            for (rule, e) in rules.iter().zip(&saved.entries) {
                e.decision.validate(view)?;
                rule.validate_restore(view, &e.decision)?;
            }
            return Self::public(saved.entries.iter().map(|e| &e.decision), view.companies);
        }
        ensure!(g.scenario_rules.is_none(), "Use resume for a scenario checkpoint");
        for (rule, e) in rules.iter().zip(&mut entries) {
            e.decision = rule.decide(view, &[Event::ScenarioStarted], &e.decision)?;
            e.decision.validate(view)?;
        }
        let public = Self::public(entries.iter().map(|e| &e.decision), view.companies)?;
        g.scenario_rules = Some(Box::new(Self { format: 1, entries }));
        Ok(public)
    }

    /// Stage the whole batch. A failed callback, invalid effect or conflicting
    /// victory leaves every namespace and the public projection untouched.
    pub(super) fn update(g: &mut Game, rules: &Rules, events: &[Event], public: &mut Scenario) -> Result<Option<Vec<u8>>> {
        let Some(saved) = &g.scenario_rules else { return Ok(None) };
        let view = View::from(&*g);
        let mut pending = Vec::with_capacity(rules.len());
        let mut winners = None;
        for (rule, e) in rules.iter().zip(&saved.entries) {
            let next = rule.decide(view, events, &e.decision)?;
            next.validate(view)?;
            ensure!(
                next.blocked_industries.iter().all(|k| e.decision.blocked_industries.binary_search(k).is_ok()),
                "Cannot relock an industry"
            );
            if !matches!(events, [Event::Finished { .. }])
                && let Some(ids) = rule.victory(view, &next)?
            {
                ensure!(
                    !ids.is_empty()
                        && ids.windows(2).all(|p| p[0] < p[1])
                        && ids.iter().all(|&i| g.players.get(i as usize).is_some_and(|p| !p.out)),
                    "Invalid scenario winners"
                );
                ensure!(winners.as_ref().is_none_or(|old| old == &ids), "Conflicting scenario winners");
                winners = Some(ids);
            }
            pending.push(next);
        }
        let merged = Self::public(pending.iter(), view.companies)?;
        if let Some(saved) = &mut g.scenario_rules {
            for (e, next) in saved.entries.iter_mut().zip(pending) {
                e.decision = next;
            }
        }
        *public = merged;
        Ok(winners)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{industries::IndustryType, world::World};
    use serde_json::json;

    struct Lock(&'static str, bool);
    impl Rule for Lock {
        fn identity(&self) -> Identity {
            Identity { id: self.0.into(), version: 1, config: json!({}), content_hash: [1; 32] }
        }
        fn validate_restore(&self, _: View<'_>, _: &Decision) -> Result<()> {
            Ok(())
        }
        fn decide(&self, _: View<'_>, events: &[Event], _: &Decision) -> Result<Decision> {
            let first = matches!(events, [Event::ScenarioStarted]);
            Ok(Decision {
                private: serde_json::from_value(json!({"fresh":first}))?,
                blocked_industries: if first || self.1 { vec![0] } else { vec![] },
                objective: None,
            })
        }
        fn victory(&self, _: View<'_>, _: &Decision) -> Result<Option<Vec<u8>>> {
            Ok((self.0 == "invalid").then_some(vec![255]))
        }
    }

    #[test]
    fn multiplayer_scenario_atomicity() -> Result<()> {
        let mut world = World::default();
        world.industry_types.push(IndustryType { in_city: true, ..Default::default() });
        let mut g = Game::new(world);
        let rules = |name| -> Rules { vec![Box::new(Lock("first", false)), Box::new(Lock(name, true))] };
        assert!(Saved::attach(&mut g, &rules("first"), false).is_err());
        let bad = rules("invalid");
        let mut public = Saved::attach(&mut g, &bad, false)?;
        let before = g.scenario_rules.clone();
        let events = [Event::CalendarChanged { year: 1840, month: 1 }];
        assert!(Saved::update(&mut g, &bad, &events, &mut public).is_err());
        assert_eq!(g.scenario_rules, before);
        assert!(!public.allows(0));
        g.scenario_rules = None;
        let good = rules("second");
        let mut public = Saved::attach(&mut g, &good, false)?;
        Saved::update(&mut g, &good, &events, &mut public)?;
        assert!(!public.allows(0), "one veto remains");
        let saved = g.scenario_rules.as_mut().unwrap();
        assert!(saved.entries[0].decision.blocked_industries.is_empty());
        assert_eq!(saved.entries[1].decision.blocked_industries, [0]);
        saved.format += 1;
        assert!(Saved::attach(&mut g, &good, true).is_err());
        Ok(())
    }

    #[test]
    fn multiplayer_scenario_record_limits() {
        let mut data = serde_json::Map::new();
        data.insert("a".into(), json!("x".repeat(128 * 1024)));
        assert!(record(&data).is_err());
        data.insert("a".into(), json!([1, 2]));
        assert!(record(&data).is_err());
        let mut deep = json!(1);
        for _ in 0..16 {
            deep = json!({"k":deep});
        }
        data.insert("a".into(), deep);
        assert!(record(&data).is_err());
    }
}
