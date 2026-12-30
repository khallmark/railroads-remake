//! Text added to Scenario Setup since the original game. Keep the English keys in the
//! controls so the usual lookup works for measuring, drawing and tooltips alike.

use super::{HashMap, LANGUAGES, key};

// Columns after English follow LANGUAGES: German, Spanish, French, Italian, Dutch.
type Row = (&'static str, [&'static str; LANGUAGES.len() - 1]);
const TEXT: &[Row] = &[
    ("Rules: {}", ["Regeln: {}", "Reglas: {}", "Règles : {}", "Regole: {}", "Regels: {}"]),
    ("Game Rules", ["Spielregeln", "Reglas del juego", "Règles du jeu", "Regole di gioco", "Spelregels"]),
    (
        "Change the rules of this game, add cash, skip time and more.",
        [
            "Ändere die Spielregeln, füge Geld hinzu, überspringe Zeit und mehr.",
            "Cambia las reglas de la partida, añade dinero, avanza el tiempo y mucho más.",
            "Modifiez les règles, ajoutez de l’argent, avancez dans le temps et plus encore.",
            "Cambia le regole, aggiungi denaro, avanza nel tempo e altro ancora.",
            "Wijzig de spelregels, voeg geld toe, sla tijd over en meer.",
        ],
    ),
    ("Difficulty:", ["Schwierigkeit:", "Dificultad:", "Difficulté :", "Difficoltà:", "Moeilijkheid:"]),
    ("Customize...", ["Anpassen...", "Personalizar...", "Personnaliser...", "Personalizza...", "Aanpassen..."]),
    ("Map Size:", ["Kartengröße:", "Tamaño del mapa:", "Taille de la carte :", "Dimensioni mappa:", "Kaartgrootte:"]),
    ("Original", ["Originalgröße", "Original", "D’origine", "Originale", "Origineel"]),
    ("Large (1.5x)", ["Groß (1,5x)", "Grande (1,5x)", "Grande (1,5x)", "Grande (1,5x)", "Groot (1,5x)"]),
    ("Huge (2x)", ["Riesig (2x)", "Enorme (2x)", "Immense (2x)", "Enorme (2x)", "Enorm (2x)"]),
    (
        "Original city placement",
        [
            "Ursprüngliche Stadtpositionen",
            "Ciudades: ubicación original",
            "Placement d’origine des villes",
            "Posizione originale delle città",
            "Oorspronkelijke stadslocaties",
        ],
    ),
    (
        "Enhanced city placement",
        [
            "Verbesserte Stadtpositionen",
            "Ciudades: ubicación mejorada",
            "Placement amélioré des villes",
            "Posizione migliorata delle città",
            "Verbeterde stadslocaties",
        ],
    ),
    ("Randomized map", ["Zufallskarte", "Mapa aleatorio", "Carte aléatoire", "Mappa casuale", "Willekeurige kaart"]),
    (
        "Test mode: unlimited money",
        [
            "Testmodus: unbegrenzt Geld",
            "Modo de prueba: dinero ilimitado",
            "Mode test : argent illimité",
            "Modalità test: denaro illimitato",
            "Testmodus: onbeperkt geld",
        ],
    ),
    (
        "Player Maps...",
        ["Spielerkarten...", "Mapas de jugadores...", "Cartes des joueurs...", "Mappe dei giocatori...", "Spelerskaarten..."],
    ),
    (
        "This map uses its original city sites.",
        [
            "Auf dieser Karte liegen die Städte an ihren ursprünglichen Positionen.",
            "En este mapa, las ciudades conservan su ubicación original.",
            "Sur cette carte, les villes conservent leur emplacement d’origine.",
            "Su questa mappa le città mantengono la posizione originale.",
            "Op deze kaart staan de steden op hun oorspronkelijke locaties.",
        ],
    ),
    (
        "Turn off both random options to choose city placement.",
        [
            "Schalte beide Zufallsoptionen aus, um die Stadtpositionen auszuwählen.",
            "Desactiva las dos opciones aleatorias para elegir la ubicación de las ciudades.",
            "Désactivez les deux options aléatoires pour choisir le placement des villes.",
            "Disattiva entrambe le opzioni casuali per scegliere la posizione delle città.",
            "Schakel beide opties voor willekeurige plaatsing uit om de stadslocaties te kiezen.",
        ],
    ),
    (
        "Original uses scenario coordinates. Enhanced corrects city locations and adds regional towns on larger maps where available.",
        [
            "Die ursprünglichen Stadtpositionen entsprechen den Koordinaten des Szenarios. Die verbesserte Variante korrigiert die Positionen und ergänzt auf größeren Karten nach Möglichkeit weitere Orte der Region.",
            "La ubicación original usa las coordenadas del escenario. La mejorada corrige la ubicación de las ciudades y añade localidades de la región en mapas más grandes cuando es posible.",
            "Le placement d’origine utilise les coordonnées du scénario. Le placement amélioré corrige la position des villes et ajoute, si possible, des localités de la région sur les grandes cartes.",
            "La posizione originale segue le coordinate dello scenario. Quella migliorata corregge la posizione delle città e, dove possibile, aggiunge centri abitati della regione sulle mappe più grandi.",
            "De oorspronkelijke locaties volgen de coördinaten van het scenario. De verbeterde optie corrigeert de stadslocaties en voegt op grotere kaarten waar mogelijk plaatsen uit de regio toe.",
        ],
    ),
    (
        "Play a map made by another player.",
        [
            "Spiele auf einer Karte, die ein anderer Spieler erstellt hat.",
            "Juega en un mapa creado por otro jugador.",
            "Jouez sur une carte créée par un autre joueur.",
            "Gioca su una mappa creata da un altro giocatore.",
            "Speel op een kaart die door een andere speler is gemaakt.",
        ],
    ),
    (
        "Change engines, prices, trains, rivals and other rules.",
        [
            "Ändere Lokomotiven, Preise, Züge, Konkurrenten und weitere Spielregeln.",
            "Cambia las locomotoras, los precios, los trenes, los rivales y otras reglas.",
            "Modifiez les locomotives, les prix, les trains, les adversaires et les autres règles.",
            "Modifica locomotive, prezzi, treni, avversari e altre regole.",
            "Pas locomotieven, prijzen, treinen, tegenstanders en andere spelregels aan.",
        ],
    ),
    (
        "Preview unavailable",
        [
            "Keine Vorschau verfügbar",
            "Vista previa no disponible",
            "Aperçu indisponible",
            "Anteprima non disponibile",
            "Geen voorbeeld beschikbaar",
        ],
    ),
    (
        "Drawing map...",
        [
            "Karte wird gezeichnet...",
            "Dibujando el mapa...",
            "Création de la carte...",
            "Disegno della mappa...",
            "Kaart wordt getekend...",
        ],
    ),
];

pub(super) fn add(texts: &mut HashMap<u32, String>, language: usize) {
    for (english, translations) in TEXT {
        texts.entry(key(english)).or_insert_with(|| translations[language].into());
    }
}

// Keep these separate from the general dictionary. In particular, the game's Spanish and
// Italian translations of "Custom" refer to customs duties.
const PRESETS: &[Row] = &[
    ("Custom", ["Individuell", "A medida", "Sur mesure", "Su misura", "Aangepast"]),
    ("Standard", ["Standard", "Estándar", "Standard", "Standard", "Standaard"]),
    ("Easy Money", ["Leichtes Geld", "Dinero fácil", "Argent facile", "Soldi facili", "Snel geld"]),
    ("Hard Times", ["Harte Zeiten", "Tiempos difíciles", "Temps difficiles", "Tempi difficili", "Zware tijden"]),
    ("Boom", ["Aufschwung", "Auge", "Essor", "Espansione", "Bloei"]),
    ("Long Eras", ["Lange Epochen", "Eras largas", "Longues périodes", "Epoche lunghe", "Lange tijdperken"]),
    ("Fast Trains", ["Schnelle Züge", "Trenes rápidos", "Trains rapides", "Treni veloci", "Snelle treinen"]),
    ("Quiet Rivals", ["Ruhige Gegner", "Rivales tranquilos", "Rivaux calmes", "Rivali tranquilli", "Rustige rivalen"]),
    ("Ruthless Rivals", ["Skrupellose Gegner", "Rivales despiadados", "Rivaux sans pitié", "Rivali spietati", "Meedogenloze rivalen"]),
    ("Classic Rivals", ["Klassische Gegner", "Rivales clásicos", "Rivaux classiques", "Rivali classici", "Klassieke rivalen"]),
    ("Train Museum", ["Eisenbahnmuseum", "Museo ferroviario", "Musée du train", "Museo ferroviario", "Spoorwegmuseum"]),
];

/// Display name of a built-in rule set in the Scenario Setup difficulty box.
pub fn preset(name: &str) -> &str {
    let code = super::code();
    let Some(language) = LANGUAGES[1..].iter().position(|l| l.0 == code) else { return name };
    PRESETS.iter().find(|row| row.0 == name).map_or(name, |row| row.1[language])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_has_every_language_and_preserves_overrides() {
        assert_eq!(LANGUAGES[1..].iter().map(|l| l.0).collect::<Vec<_>>(), ["DEU", "ESP", "FRA", "ITA", "NLD"]);
        for (language, _) in LANGUAGES[1..].iter().enumerate() {
            let mut texts = HashMap::from([(key("Map Size:"), "Mod".into())]);
            add(&mut texts, language);
            assert_eq!(texts.len(), TEXT.len());
            assert_eq!(texts[&key("Map Size:")], "Mod");
            for (name, labels) in TEXT.iter().chain(PRESETS) {
                assert!(!labels[language].trim().is_empty(), "{name}");
            }
        }
        for (name, _) in crate::rules::ready() {
            assert!(PRESETS.iter().any(|row| row.0 == name), "{name}");
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn setup_uses_the_active_language_for_labels_and_tooltips() {
        use crate::lang::{both, code, plain, speak, tr};
        let install = crate::world::install_dir();
        for (language, &(pack, _)) in LANGUAGES[1..].iter().enumerate() {
            speak(&install, pack);
            if code() != pack {
                continue;
            }
            for (name, labels) in TEXT {
                assert_eq!(tr(name), labels[language], "{pack}: {name}");
                assert_eq!(both("", name).1, labels[language], "{pack}: {name}");
            }
            for (name, labels) in PRESETS {
                assert_eq!(preset(name), labels[language]);
            }
            let _english = plain();
            assert_eq!(tr("Enhanced city placement"), "Enhanced city placement");
            assert_eq!(preset("Custom"), "Custom");
        }
    }
}
