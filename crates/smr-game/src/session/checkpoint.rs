//! Only the host writes these. A fresh epoch gets fresh files and fresh invitations.
use super::{Game, World};
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, sync::mpsc::Receiver};

pub(super) fn write(game: &Game, path: &Path) -> Receiver<Result<()>> {
    // Alternating independent atomic replacements keep the previous good revision.
    let backup = path.with_extension("previous.match");
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    let target = if modified(path) > modified(&backup) { backup } else { path.to_owned() };
    game.save_aside(target)
}

pub(super) fn restore(dir: &Path, world: World, reload: impl Fn() -> Result<World>) -> Result<Game> {
    let mut entries = Vec::new();
    for file in fs::read_dir(dir).context("No checkpoint for this map")? {
        let p = file?.path();
        if p.extension().is_some_and(|e| e == "match") {
            entries.push((p.metadata()?.modified()?, p));
        }
    }
    entries.sort_unstable();
    let (_, latest) = entries.pop().context("No checkpoint for this map")?;
    let mut game = match Game::load_game(world, &latest) {
        Ok(g) => g,
        Err(err) => {
            // Never fall back to an unrelated match played on the same scenario.
            let prefix = latest.file_stem().and_then(|x| x.to_str()).context("Invalid match file")?.trim_end_matches(".previous");
            let other = if latest.ends_with(format!("{prefix}.match")) { "previous.match" } else { "match" };
            let backup = dir.join(format!("{prefix}.{other}"));
            if !backup.exists() {
                return Err(err);
            }
            Game::load_game(reload()?, &backup)?
        }
    };
    let n = game.players.iter().take_while(|p| !p.ai).count();
    ensure!(
        (2..=4).contains(&n) && game.players[n..].iter().all(|p| p.ai) && game.players[1..n].iter().all(|p| p.progress.is_some()),
        "Invalid saved seats"
    );
    let mut taken = vec![false; game.players.len()];
    for d in &game.decisions {
        let (a, b) = (d.buyer as usize, d.victim as usize);
        ensure!(
            a < n
                && b < game.players.len()
                && a != b
                && !taken[a]
                && !taken[b]
                && !game.players[a].out
                && !game.players[b].out
                && game.companies[b].held[a] == crate::stocks::SHARES
                && d.remaining_ms <= 30_000,
            "Invalid saved buyout"
        );
        taken[a] = true;
        taken[b] = true;
    }
    game.net.humans = n;
    Ok(game)
}
