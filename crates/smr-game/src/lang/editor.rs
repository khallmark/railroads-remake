//! Additional text for Game Rules and Player Maps. Keep short, context-specific labels
//! (such as "Reset", which means reset elevation in the French game) local to these windows.
use super::{HashMap, LANGUAGES};
use std::cell::Cell;

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

pub struct Editor(bool);

impl Drop for Editor {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

/// Enable the editor vocabulary on the UI thread until the window closes.
#[must_use]
pub fn editor() -> Editor {
    Editor(ACTIVE.replace(true))
}

pub(super) fn active() -> bool {
    ACTIVE.get()
}

pub(super) fn dictionary(language: usize) -> HashMap<&'static str, &'static str> {
    TEXT.iter().map(|(key, labels)| (*key, labels[language])).collect()
}

/// A translated message with one variable, such as a name or a number.
pub fn filled(pattern: &str, value: impl std::fmt::Display) -> String {
    super::tr(pattern).replacen("{}", &value.to_string(), 1)
}

// As in setup.rs, columns are German, Spanish, French, Italian and Dutch.
const TEXT: &[(&str, [&str; LANGUAGES.len() - 1])] = &[
    // Rule labels and descriptions
    (
        "All engines from the start",
        [
            "Alle Loks von Anfang an",
            "Todas las locomotoras desde el inicio",
            "Toutes les locomotives dès le début",
            "Tutte le locomotive fin dall’inizio",
            "Alle locomotieven vanaf het begin",
        ],
    ),
    (
        "If selected, every engine can be bought in any year.",
        [
            "Alle Loks sind in jedem Jahr erhältlich.",
            "Permite comprar cualquier locomotora en cualquier año.",
            "Toutes les locomotives sont en vente chaque année.",
            "Puoi comprare qualsiasi locomotiva in ogni anno.",
            "Elke locomotief is in elk jaar te koop.",
        ],
    ),
    ("Years on Sale", ["Verkaufsdauer", "Años en venta", "Durée de vente", "Anni in vendita", "Verkoopduur"]),
    (
        "How long an engine stays on sale.",
        [
            "Wie lange eine Lok erhältlich bleibt.",
            "Cuánto tiempo se vende cada locomotora.",
            "Durée de commercialisation d’une locomotive.",
            "Per quanto tempo resta in vendita una locomotiva.",
            "Hoelang een locomotief te koop blijft.",
        ],
    ),
    ("Starting Cash", ["Startkapital", "Capital inicial", "Capital initial", "Capitale iniziale", "Startkapitaal"]),
    (
        "Cash at the start of a game. Has no effect on a game in progress.",
        [
            "Kapital bei Spielbeginn. Laufende Spiele bleiben unverändert.",
            "Dinero al empezar. No afecta a las partidas en curso.",
            "Fonds de départ. Aucun effet sur une partie en cours.",
            "Fondi iniziali. Non incide sulle partite in corso.",
            "Geld bij aanvang. Geen effect op een lopend spel.",
        ],
    ),
    (
        "Passenger and Mail Income",
        ["Fahrgeld und Porto", "Pasajeros y correo", "Voyageurs et courrier", "Passeggeri e posta", "Reizigers en post"],
    ),
    (
        "Money earned for delivering passengers and mail.",
        [
            "Einnahmen aus Personen- und Postverkehr.",
            "Ingresos por transportar pasajeros y correo.",
            "Recettes du transport de voyageurs et de courrier.",
            "Ricavi dal trasporto di passeggeri e posta.",
            "Opbrengst van reizigers- en postvervoer.",
        ],
    ),
    ("Freight Income", ["Frachterlöse", "Ingresos por carga", "Revenus du fret", "Ricavi merci", "Vrachtinkomsten"]),
    (
        "Money earned for delivering all other goods.",
        [
            "Einnahmen aus allen anderen Gütertransporten.",
            "Ingresos por entregar las demás mercancías.",
            "Recettes du transport des autres marchandises.",
            "Ricavi dal trasporto delle altre merci.",
            "Opbrengst van het vervoer van alle andere goederen.",
        ],
    ),
    ("Industry Income", ["Industrieerträge", "Ingresos industriales", "Revenus industriels", "Ricavi industriali", "Industrie-inkomsten"]),
    (
        "Money an industry earns for its owner.",
        [
            "Gewinn eines Betriebs für seinen Besitzer.",
            "Beneficios de una industria para su dueño.",
            "Bénéfice que rapporte une industrie à son propriétaire.",
            "Guadagni del proprietario di un’industria.",
            "Wat een fabriek voor de eigenaar verdient.",
        ],
    ),
    ("Track Prices", ["Gleiskosten", "Coste de las vías", "Prix des voies", "Costo dei binari", "Spoorkosten"]),
    (
        "Cost of track, bridges and tunnels.",
        [
            "Kosten für Gleise, Brücken und Tunnel.",
            "Coste de vías, puentes y túneles.",
            "Coût des voies, des ponts et des tunnels.",
            "Costo di binari, ponti e gallerie.",
            "Kosten van spoor, bruggen en tunnels.",
        ],
    ),
    ("Station Prices", ["Bahnhofskosten", "Coste de las estaciones", "Prix des gares", "Costo delle stazioni", "Stationskosten"]),
    (
        "Cost of stations, annexes and upgrades.",
        [
            "Kosten für Bahnhöfe, Anbauten und Ausbau.",
            "Coste de estaciones, anexos y mejoras.",
            "Coût des gares, annexes et améliorations.",
            "Costo di stazioni, annessi e migliorie.",
            "Kosten van stations, bijgebouwen en verbeteringen.",
        ],
    ),
    ("Engine Prices", ["Lokpreise", "Precio de las locomotoras", "Prix des locomotives", "Prezzo delle locomotive", "Locomotiefprijzen"]),
    (
        "Cost of new trains and engines.",
        [
            "Kosten neuer Züge und Lokomotiven.",
            "Coste de trenes y locomotoras nuevos.",
            "Coût des trains et locomotives neufs.",
            "Costo di nuovi treni e locomotive.",
            "Kosten van nieuwe treinen en locomotieven.",
        ],
    ),
    ("Train Maintenance", ["Zugwartung", "Mantenimiento de trenes", "Entretien des trains", "Manutenzione treni", "Treinonderhoud"]),
    (
        "Cost of keeping trains running.",
        [
            "Laufende Wartungskosten der Züge.",
            "Coste de mantener los trenes en servicio.",
            "Coût du maintien des trains en service.",
            "Costo per mantenere i treni in servizio.",
            "Kosten om de treinen te laten rijden.",
        ],
    ),
    ("Industry Prices", ["Industriekosten", "Coste de las industrias", "Prix des industries", "Costo delle industrie", "Industriekosten"]),
    (
        "Cost of new industries, and the opening bid in industry auctions.",
        [
            "Baukosten und Startgebote bei Industrieversteigerungen.",
            "Coste de nuevas industrias y puja inicial en subastas industriales.",
            "Coût des nouvelles industries et mise à prix aux enchères.",
            "Costo delle nuove industrie e base d’asta per le industrie.",
            "Kosten van nieuwe fabrieken en openingsbod bij veilingen.",
        ],
    ),
    ("Year Length", ["Jahresdauer", "Duración del año", "Durée de l’année", "Durata dell’anno", "Jaarlengte"]),
    (
        "Longer years give you more time in each era. Trains keep their speed.",
        [
            "Längere Jahre bieten mehr Zeit pro Epoche. Züge bleiben gleich schnell.",
            "Años más largos dan más tiempo por era sin cambiar la velocidad de los trenes.",
            "Des années plus longues prolongent les époques sans ralentir les trains.",
            "Anni più lunghi danno più tempo per epoca. La velocità dei treni non cambia.",
            "Langere jaren geven meer tijd per tijdperk. Treinen rijden even snel.",
        ],
    ),
    ("Production", ["Produktion", "Producción", "Production", "Produzione", "Productie"]),
    (
        "How fast cities and industries produce and process goods.",
        [
            "Tempo der Warenproduktion und -verarbeitung in Städten und Betrieben.",
            "Ritmo al que ciudades e industrias producen y procesan bienes.",
            "Vitesse de production et de traitement des biens en ville et en usine.",
            "Velocità di produzione e lavorazione delle merci in città e nelle industrie.",
            "Hoe snel steden en fabrieken goederen maken en verwerken.",
        ],
    ),
    ("Demand", ["Nachfrage", "Demanda", "Demande", "Domanda", "Vraag"]),
    (
        "How fast prices recover after deliveries.",
        [
            "Wie schnell sich Preise nach Lieferungen erholen.",
            "Rapidez con la que se recuperan los precios tras una entrega.",
            "Vitesse de remontée des prix après livraison.",
            "Rapidità di ripresa dei prezzi dopo le consegne.",
            "Hoe snel prijzen na leveringen herstellen.",
        ],
    ),
    ("City Growth", ["Stadtwachstum", "Crecimiento urbano", "Croissance des villes", "Crescita urbana", "Stadsgroei"]),
    (
        "How fast cities grow from deliveries.",
        [
            "Wie schnell Städte durch Lieferungen wachsen.",
            "Ritmo de crecimiento de las ciudades al recibir entregas.",
            "Vitesse de croissance des villes grâce aux livraisons.",
            "Velocità di crescita delle città grazie alle consegne.",
            "Hoe snel steden groeien door leveringen.",
        ],
    ),
    (
        "Industry Growth",
        ["Industriewachstum", "Crecimiento industrial", "Croissance industrielle", "Crescita industriale", "Industriegroei"],
    ),
    (
        "How fast industries grow when trains serve them.",
        [
            "Wie schnell Betriebe mit Bahnanschluss wachsen.",
            "Ritmo de crecimiento de las industrias con servicio ferroviario.",
            "Vitesse de croissance des industries desservies par le train.",
            "Velocità di crescita delle industrie servite dai treni.",
            "Hoe snel fabrieken met treinverkeer groeien.",
        ],
    ),
    (
        "Cities and industries can shrink",
        [
            "Städte und Betriebe können schrumpfen",
            "Las ciudades e industrias pueden reducirse",
            "Les villes et industries peuvent décliner",
            "Città e industrie possono ridursi",
            "Steden en fabrieken kunnen krimpen",
        ],
    ),
    (
        "If selected, places without train service get smaller.",
        [
            "Orte ohne Zugverkehr werden kleiner.",
            "Los lugares sin servicio ferroviario se reducen.",
            "Les sites sans desserte ferroviaire déclinent.",
            "Le località prive di servizio ferroviario si riducono.",
            "Plaatsen zonder treinverkeer worden kleiner.",
        ],
    ),
    ("News Events", ["Ereignisse", "Noticias", "Événements", "Eventi", "Nieuws"]),
    (
        "How often events change the prices of goods or shares.",
        [
            "Wie oft Ereignisse Warenpreise oder Aktienkurse ändern.",
            "Frecuencia con que las noticias alteran los precios o las acciones.",
            "Fréquence des événements influant sur les prix ou les cours.",
            "Frequenza degli eventi che modificano i prezzi di merci o azioni.",
            "Hoe vaak nieuws de goederenprijzen of aandelenkoersen beïnvloedt.",
        ],
    ),
    ("Mayor Offers", ["Bürgermeisterangebote", "Ofertas de alcaldes", "Offres des maires", "Offerte dei sindaci", "Burgemeestersaanbod"]),
    (
        "How often mayors offer cash for a delivery.",
        [
            "Wie oft Bürgermeister für Lieferungen Prämien anbieten.",
            "Frecuencia con que los alcaldes ofrecen dinero por entregas.",
            "Fréquence des primes de livraison proposées par les maires.",
            "Frequenza dei premi offerti dai sindaci per le consegne.",
            "Hoe vaak burgemeesters geld bieden voor een levering.",
        ],
    ),
    ("Patents", ["Patente", "Patentes", "Brevets", "Brevetti", "Octrooien"]),
    (
        "How often patents come up for auction.",
        [
            "Wie oft Patente versteigert werden.",
            "Frecuencia de las subastas de patentes.",
            "Fréquence des enchères de brevets.",
            "Frequenza delle aste di brevetti.",
            "Hoe vaak octrooien worden geveild.",
        ],
    ),
    ("Speed", ["Tempo", "Velocidad", "Vitesse", "Velocità", "Snelheid"]),
    (
        "Top speed of all engines.",
        [
            "Höchstgeschwindigkeit aller Loks.",
            "Velocidad máxima de todas las locomotoras.",
            "Vitesse maximale de toutes les locomotives.",
            "Velocità massima di tutte le locomotive.",
            "Topsnelheid van alle locomotieven.",
        ],
    ),
    ("Power", ["Zugkraft", "Potencia", "Puissance", "Potenza", "Trekkracht"]),
    (
        "How much engines can pull before they slow down.",
        [
            "Welche Last eine Lok ohne Tempoverlust ziehen kann.",
            "Carga que puede arrastrar una locomotora sin perder velocidad.",
            "Charge qu’une locomotive peut tracter sans ralentir.",
            "Carico trainabile senza perdere velocità.",
            "Hoeveel een locomotief kan trekken zonder te vertragen.",
        ],
    ),
    ("Hills", ["Steigungen", "Pendientes", "Pentes", "Pendenze", "Hellingen"]),
    (
        "How much hills slow trains down.",
        [
            "Wie stark Steigungen Züge bremsen.",
            "Cuánto frenan las pendientes a los trenes.",
            "Ralentissement des trains en pente.",
            "Quanto le pendenze rallentano i treni.",
            "Hoe sterk hellingen treinen afremmen.",
        ],
    ),
    ("Curves", ["Kurven", "Curvas", "Virages", "Curve", "Bochten"]),
    (
        "How much curves slow trains down.",
        [
            "Wie stark Kurven Züge bremsen.",
            "Cuánto frenan las curvas a los trenes.",
            "Ralentissement des trains en virage.",
            "Quanto le curve rallentano i treni.",
            "Hoe sterk bochten treinen afremmen.",
        ],
    ),
    ("Loading Time", ["Ladezeit", "Tiempo de carga", "Temps de chargement", "Tempo di carico", "Laadtijd"]),
    (
        "How long it takes to load and unload cars.",
        [
            "Dauer des Be- und Entladens der Waggons.",
            "Tiempo de carga y descarga de los vagones.",
            "Durée du chargement et du déchargement des wagons.",
            "Tempo per caricare e scaricare i vagoni.",
            "Hoelang het laden en lossen van wagons duurt.",
        ],
    ),
    (
        "Long passenger cars",
        ["Lange Personenwagen", "Coches de pasajeros largos", "Voitures longues", "Carrozze passeggeri lunghe", "Lange rijtuigen"],
    ),
    (
        "Use longer steel passenger and mail cars on new trains, when adding cars or changing engines.",
        [
            "Lange Stahlwagen für Reisende und Post bei neuen Zügen, Zusatzwagen und Lokwechseln.",
            "Coches largos de acero para pasajeros y correo en trenes nuevos, al añadir vagones o cambiar de locomotora.",
            "Voitures et fourgons postaux longs en acier à la création, à l’ajout de wagons ou au changement de locomotive.",
            "Vagoni lunghi in acciaio per passeggeri e posta sui nuovi treni, aggiungendo vagoni o cambiando locomotiva.",
            "Lange stalen reizigers- en postrijtuigen bij nieuwe treinen, extra wagons of een andere locomotief.",
        ],
    ),
    (
        "Engine Wear",
        ["Lokverschleiß", "Desgaste de locomotoras", "Usure des locomotives", "Usura delle locomotive", "Slijtage locomotieven"],
    ),
    (
        "How fast engines wear out. Old engines are slower and cost more to maintain.",
        [
            "Alte Loks sind langsamer und teurer im Unterhalt.",
            "Las locomotoras desgastadas van más despacio y requieren más mantenimiento.",
            "Les locomotives usées roulent moins vite et coûtent plus cher à entretenir.",
            "Le locomotive usurate sono più lente e costano di più da mantenere.",
            "Versleten locomotieven zijn trager en duurder in onderhoud.",
        ],
    ),
    ("Train Routing", ["Streckenwahl", "Rutas de trenes", "Itinéraires des trains", "Percorsi dei treni", "Routekeuze"]),
    (
        "Smart trains plan ahead and wait less. Classic trains only check the next signal.",
        [
            "Intelligente Züge planen voraus. Klassische prüfen nur das nächste Signal.",
            "Los trenes inteligentes anticipan la ruta. Los clásicos solo miran la próxima señal.",
            "Les trains intelligents anticipent. Les classiques ne vérifient que le prochain signal.",
            "I treni intelligenti pianificano. Quelli classici guardano solo il prossimo segnale.",
            "Slimme treinen plannen vooruit. Klassieke kijken alleen naar het volgende sein.",
        ],
    ),
    ("Rival AI", ["Gegner-KI", "IA de los rivales", "IA des adversaires", "IA degli avversari", "AI van rivalen"]),
    (
        "Smart rivals work out the profit of a line or train before they buy it.",
        [
            "Intelligente Gegner prüfen vor dem Kauf den Gewinn einer Linie oder eines Zuges.",
            "Los rivales inteligentes calculan la rentabilidad de una línea o tren antes de comprar.",
            "Les adversaires intelligents évaluent la rentabilité d’une ligne ou d’un train avant l’achat.",
            "Gli avversari intelligenti stimano i profitti di linee e treni prima dell’acquisto.",
            "Slimme rivalen berekenen vóór aankoop de winst van een lijn of trein.",
        ],
    ),
    ("Engine Choice", ["Lokwahl", "Elección de locomotora", "Choix des locomotives", "Scelta della locomotiva", "Locomotiefkeuze"]),
    (
        "How rivals pick from the engines you allow them.",
        [
            "Wie Gegner unter den erlaubten Loks wählen.",
            "Cómo eligen los rivales entre las locomotoras permitidas.",
            "Choix des adversaires parmi les locomotives autorisées.",
            "Come gli avversari scelgono fra le locomotive consentite.",
            "Hoe rivalen uit de toegestane locomotieven kiezen.",
        ],
    ),
    ("Pace", ["Bautempo", "Ritmo", "Rythme", "Ritmo", "Tempo"]),
    (
        "How fast rivals build and buy.",
        [
            "Wie schnell Gegner bauen und kaufen.",
            "Rapidez con que los rivales construyen y compran.",
            "Vitesse de construction et d’achat des adversaires.",
            "Velocità di costruzione e acquisto degli avversari.",
            "Hoe snel rivalen bouwen en kopen.",
        ],
    ),
    ("Your Head Start", ["Dein Vorsprung", "Ventaja inicial", "Avance initiale", "Vantaggio iniziale", "Je voorsprong"]),
    (
        "How long rivals wait before they start building.",
        [
            "Wie lange Gegner mit dem Bauen warten.",
            "Cuánto esperan los rivales antes de construir.",
            "Délai avant que les adversaires commencent à construire.",
            "Quanto attendono gli avversari prima di costruire.",
            "Hoelang rivalen wachten voordat ze bouwen.",
        ],
    ),
    ("Avoid Your Cities", ["Deine Städte meiden", "Evitar tus ciudades", "Éviter vos villes", "Evita le tue città", "Je steden mijden"]),
    (
        "When rivals stay away from cities you already serve.",
        [
            "Wann Gegner bereits von dir bediente Städte meiden.",
            "Cuándo evitan los rivales las ciudades que ya atiendes.",
            "Quand les adversaires évitent les villes que vous desservez.",
            "Quando gli avversari evitano le città che già servi.",
            "Wanneer rivalen steden mijden die je al bedient.",
        ],
    ),
    ("Temper", ["Aggressivität", "Agresividad", "Agressivité", "Aggressività", "Agressiviteit"]),
    (
        "How aggressive rivals are with shares and at auctions.",
        [
            "Verhalten der Gegner beim Aktienhandel und bei Auktionen.",
            "Agresividad de los rivales en bolsa y en las subastas.",
            "Agressivité des adversaires en bourse et aux enchères.",
            "Aggressività degli avversari in borsa e alle aste.",
            "Hoe fel rivalen handelen op de beurs en bij veilingen.",
        ],
    ),
    ("Train Limit", ["Zuglimit", "Límite de trenes", "Limite de trains", "Limite di treni", "Treinlimiet"]),
    (
        "The most trains each rival can have.",
        [
            "Höchstzahl der Züge pro Gegner.",
            "Número máximo de trenes por rival.",
            "Nombre maximal de trains par adversaire.",
            "Numero massimo di treni per avversario.",
            "Maximaal aantal treinen per rivaal.",
        ],
    ),
    ("Station Limit", ["Bahnhofslimit", "Límite de estaciones", "Limite de gares", "Limite di stazioni", "Stationslimiet"]),
    (
        "The most stations each rival can have.",
        [
            "Höchstzahl der Bahnhöfe pro Gegner.",
            "Número máximo de estaciones por rival.",
            "Nombre maximal de gares par adversaire.",
            "Numero massimo di stazioni per avversario.",
            "Maximaal aantal stations per rivaal.",
        ],
    ),
    (
        "Rivals buy shares",
        [
            "Gegner kaufen Aktien",
            "Los rivales compran acciones",
            "Les adversaires achètent des actions",
            "Gli avversari comprano azioni",
            "Rivalen kopen aandelen",
        ],
    ),
    (
        "If selected, rivals buy shares in other railroads, including yours.",
        [
            "Gegner kaufen Aktien anderer Bahnen, auch deiner.",
            "Los rivales compran acciones de otras compañías, incluida la tuya.",
            "Les adversaires achètent des actions des autres compagnies, dont la vôtre.",
            "Gli avversari comprano azioni di altre ferrovie, anche della tua.",
            "Rivalen kopen aandelen van andere bedrijven, ook van jou.",
        ],
    ),
    (
        "Rivals bid at auctions",
        [
            "Gegner bieten bei Auktionen",
            "Los rivales pujan en subastas",
            "Les adversaires participent aux enchères",
            "Gli avversari partecipano alle aste",
            "Rivalen bieden op veilingen",
        ],
    ),
    (
        "If selected, rivals bid for industries and patents.",
        [
            "Gegner bieten für Betriebe und Patente.",
            "Los rivales pujan por industrias y patentes.",
            "Les adversaires enchérissent sur les industries et brevets.",
            "Gli avversari fanno offerte per industrie e brevetti.",
            "Rivalen bieden op fabrieken en octrooien.",
        ],
    ),
    // Text fields and scroll bars
    ("Undo", ["Rückgängig", "Deshacer", "Annuler", "Annulla", "Ongedaan maken"]),
    ("Redo", ["Wiederholen", "Rehacer", "Rétablir", "Ripeti", "Opnieuw"]),
    ("Cut", ["Ausschneiden", "Cortar", "Couper", "Taglia", "Knippen"]),
    ("Copy", ["Kopieren", "Copiar", "Copier", "Copia", "Kopiëren"]),
    ("Paste", ["Einfügen", "Pegar", "Coller", "Incolla", "Plakken"]),
    ("Scroll Here", ["Hierhin scrollen", "Desplazar aquí", "Défiler ici", "Scorri qui", "Hierheen scrollen"]),
    ("Top", ["Anfang", "Inicio", "Début", "Inizio", "Bovenaan"]),
    ("Bottom", ["Ende", "Final", "Fin", "Fine", "Onderaan"]),
    ("Page Up", ["Seite nach oben", "Página anterior", "Page précédente", "Pagina precedente", "Pagina omhoog"]),
    ("Page Down", ["Seite nach unten", "Página siguiente", "Page suivante", "Pagina successiva", "Pagina omlaag"]),
    ("Line Up", ["Zeile nach oben", "Línea anterior", "Ligne précédente", "Riga precedente", "Regel omhoog"]),
    ("Line Down", ["Zeile nach unten", "Línea siguiente", "Ligne suivante", "Riga successiva", "Regel omlaag"]),
    // Player maps
    (
        "{} is too large",
        ["{} ist zu groß.", "{} es demasiado grande.", "{} est trop volumineux.", "{} è troppo grande.", "{} is te groot."],
    ),
    (
        "archive without a name",
        ["Archiv ohne Namen.", "Archivo sin nombre.", "Archive sans nom.", "Archivio senza nome.", "Archief zonder naam."],
    ),
    (
        "no map {} among the mods",
        [
            "Die Karte {} wurde in den Mods nicht gefunden.",
            "No se encontró el mapa {} entre los mods.",
            "Carte {} introuvable dans les mods.",
            "Mappa {} non trovata tra le mod.",
            "Kaart {} niet gevonden in de mods.",
        ],
    ),
    ("{} is missing", ["{} fehlt.", "Falta {}.", "{} est introuvable.", "Manca {}.", "{} ontbreekt."]),
    ("Player Maps", ["Spielerkarten", "Mapas de jugadores", "Cartes des joueurs", "Mappe dei giocatori", "Spelerskaarten"]),
    ("Player Map", ["Spielerkarte", "Mapa de jugador", "Carte de joueur", "Mappa di un giocatore", "Spelerskaart"]),
    (
        "Unpacking the map...",
        [
            "Karte wird entpackt...",
            "Descomprimiendo el mapa...",
            "Décompression de la carte...",
            "Estrazione della mappa...",
            "Kaart wordt uitgepakt...",
        ],
    ),
    (
        "The archive cannot be read.",
        [
            "Das Archiv ist nicht lesbar.",
            "No se puede leer el archivo.",
            "Impossible de lire l’archive.",
            "Impossibile leggere l’archivio.",
            "Het archief is onleesbaar.",
        ],
    ),
    (
        "Failed to open the map.",
        [
            "Die Karte konnte nicht geöffnet werden.",
            "No se pudo abrir el mapa.",
            "Impossible d’ouvrir la carte.",
            "Impossibile aprire la mappa.",
            "Kan de kaart niet openen.",
        ],
    ),
    ("Find:", ["Suchen:", "Buscar:", "Rechercher :", "Cerca:", "Zoeken:"]),
    ("Map", ["Karte", "Mapa", "Carte", "Mappa", "Kaart"]),
    (
        "You have no player maps yet.",
        [
            "Du hast noch keine Spielerkarten.",
            "Todavía no tienes mapas de jugadores.",
            "Vous n’avez pas encore de cartes de joueurs.",
            "Non hai ancora mappe di altri giocatori.",
            "Je hebt nog geen spelerskaarten.",
        ],
    ),
    (
        "Download maps made by players (.7z files) and put them in the mods folder.",
        [
            "Lade Karten anderer Spieler (.7z-Dateien) herunter und lege sie im Mods-Ordner ab.",
            "Descarga mapas de otros jugadores (archivos .7z) y guárdalos en la carpeta de mods.",
            "Téléchargez des cartes créées par les joueurs (fichiers .7z) et placez-les dans le dossier des mods.",
            "Scarica le mappe create dai giocatori (file .7z) e mettile nella cartella delle mod.",
            "Download kaarten van andere spelers (.7z-bestanden) en zet ze in de map met mods.",
        ],
    ),
    (
        "Open Mods Folder",
        ["Mods-Ordner öffnen", "Abrir carpeta de mods", "Ouvrir le dossier des mods", "Apri cartella delle mod", "Modmap openen"],
    ),
    (
        "The mods folder could not be opened.",
        [
            "Der Mods-Ordner konnte nicht geöffnet werden.",
            "No se pudo abrir la carpeta de mods.",
            "Impossible d’ouvrir le dossier des mods.",
            "Impossibile aprire la cartella delle mod.",
            "Kan de modmap niet openen.",
        ],
    ),
    ("of", ["von", "de", "sur", "di", "van"]),
    // Rules
    ("World", ["Welt", "Mundo", "Monde", "Mondo", "Wereld"]),
    ("Engines", ["Lokomotiven", "Locomotoras", "Locomotives", "Locomotive", "Locomotieven"]),
    ("Rivals", ["Gegner", "Rivales", "Rivaux", "Rivali", "Rivalen"]),
    ("Right Now", ["Sofort", "Ahora", "Immédiat", "Subito", "Direct"]),
    ("Level", ["Stufe", "Nivel", "Niveau", "Livello", "Niveau"]),
    ("Rules", ["Regeln", "Reglas", "Règles", "Regole", "Regels"]),
    ("Save As...", ["Speichern als...", "Guardar como...", "Enregistrer sous...", "Salva come...", "Opslaan als..."]),
    (
        "Save these rules to use them in other games.",
        [
            "Speichere diese Regeln für andere Spiele.",
            "Guarda estas reglas para otras partidas.",
            "Enregistrez ces règles pour d’autres parties.",
            "Salva queste regole per altre partite.",
            "Bewaar deze regels voor andere spellen.",
        ],
    ),
    (
        "Delete these saved rules.",
        [
            "Diese gespeicherten Regeln löschen.",
            "Elimina estas reglas guardadas.",
            "Supprimez ces règles enregistrées.",
            "Elimina queste regole salvate.",
            "Verwijder deze opgeslagen regels.",
        ],
    ),
    ("Reset", ["Zurücksetzen", "Restablecer", "Réinitialiser", "Ripristina", "Herstellen"]),
    (
        "Go back to the standard rules.",
        [
            "Zu den Standardregeln zurückkehren.",
            "Vuelve a las reglas estándar.",
            "Rétablissez les règles par défaut.",
            "Ripristina le regole standard.",
            "Herstel de standaardregels.",
        ],
    ),
    ("Surprise Me", ["Zufall", "Sorpréndeme", "Au hasard", "Sorprendimi", "Verras me"]),
    (
        "Pick a few random rules. Click again for new ones.",
        [
            "Einige Regeln zufällig ändern. Erneut klicken für andere Regeln.",
            "Elige reglas al azar. Vuelve a pulsar para generar otras.",
            "Choisissez des règles au hasard. Cliquez à nouveau pour en changer.",
            "Scegli alcune regole a caso. Fai di nuovo clic per cambiarle.",
            "Kies willekeurige regels. Klik nogmaals voor andere regels.",
        ],
    ),
    (
        "Select at least one engine for you and one for the rivals.",
        [
            "Wähle mindestens je eine Lok für dich und deine Gegner.",
            "Elige al menos una locomotora para ti y otra para los rivales.",
            "Choisissez au moins une locomotive pour vous et une pour vos rivaux.",
            "Scegli almeno una locomotiva per te e una per i rivali.",
            "Kies minstens één locomotief voor jezelf en één voor de rivalen.",
        ],
    ),
    ("Save Rules", ["Regeln speichern", "Guardar reglas", "Enregistrer les règles", "Salva regole", "Regels opslaan"]),
    (
        "This name is taken. Choose another one.",
        [
            "Dieser Name ist vergeben. Wähle einen anderen.",
            "Este nombre ya está en uso. Elige otro.",
            "Ce nom est déjà pris. Choisissez-en un autre.",
            "Questo nome è già in uso. Scegline un altro.",
            "Deze naam is al in gebruik. Kies een andere.",
        ],
    ),
    (
        "This will overwrite your saved rules with the same name.",
        [
            "Die gespeicherten Regeln dieses Namens werden ersetzt.",
            "Se sobrescribirán las reglas guardadas con este nombre.",
            "Les règles enregistrées sous ce nom seront remplacées.",
            "Le regole salvate con questo nome verranno sostituite.",
            "De opgeslagen regels met deze naam worden vervangen.",
        ],
    ),
    (
        "The rules could not be saved.",
        [
            "Die Regeln konnten nicht gespeichert werden.",
            "No se pudieron guardar las reglas.",
            "Impossible d’enregistrer les règles.",
            "Impossibile salvare le regole.",
            "Kan de regels niet opslaan.",
        ],
    ),
    (
        "Do you want to delete the rules \"{}\"?",
        [
            "Möchtest du die Regeln „{}“ löschen?",
            "¿Quieres eliminar las reglas «{}»?",
            "Voulez-vous supprimer les règles « {} » ?",
            "Vuoi eliminare le regole «{}»?",
            "Wil je de regels ‘{}’ verwijderen?",
        ],
    ),
    ("based on {}", ["auf Basis von {}", "basado en {}", "selon le niveau {}", "basato su {}", "op basis van {}"]),
    ("1 change", ["1 Änderung", "1 cambio", "1 modification", "1 modifica", "1 wijziging"]),
    ("{} changes", ["{} Änderungen", "{} cambios", "{} modifications", "{} modifiche", "{} wijzigingen"]),
    ("Free", ["Kostenlos", "Gratis", "Gratuit", "Gratis", "Gratis"]),
    ("Never", ["Nie", "Nunca", "Jamais", "Mai", "Nooit"]),
    ("Stopped", ["Angehalten", "Detenido", "À l’arrêt", "Fermo", "Stilgelegd"]),
    ("Forever", ["Unbegrenzt", "Siempre", "Indéfiniment", "Per sempre", "Altijd"]),
    ("No Limit", ["Kein Limit", "Sin límite", "Sans limite", "Nessun limite", "Geen limiet"]),
    ("1 year", ["1 Jahr", "1 año", "1 an", "1 anno", "1 jaar"]),
    ("{} years", ["{} Jahre", "{} años", "{} ans", "{} anni", "{} jaar"]),
    ("Smart", ["Intelligent", "Inteligente", "Intelligent", "Intelligente", "Slim"]),
    ("Classic", ["Klassisch", "Clásico", "Classique", "Classico", "Klassiek"]),
    ("Best for the Job", ["Am besten geeignet", "La más adecuada", "La plus adaptée", "La più adatta", "Meest geschikt"]),
    ("Newest", ["Neueste", "La más nueva", "La plus récente", "La più recente", "Nieuwste"]),
    ("Fastest", ["Schnellste", "La más rápida", "La plus rapide", "La più veloce", "Snelste"]),
    ("Strongest", ["Stärkste", "La más potente", "La plus puissante", "La più potente", "Sterkste"]),
    ("Cheapest", ["Günstigste", "La más barata", "La moins chère", "La più economica", "Goedkoopste"]),
    ("Favorites", ["Favoriten", "Favoritas", "Favorites", "Preferite", "Favorieten"]),
    ("Early Years", ["In den ersten Jahren", "Primeros años", "Premières années", "Primi anni", "Eerste jaren"]),
    ("Always", ["Immer", "Siempre", "Toujours", "Sempre", "Altijd"]),
    ("Careful", ["Vorsichtig", "Cauto", "Prudent", "Prudente", "Voorzichtig"]),
    ("Fair", ["Fair", "Justo", "Loyal", "Leale", "Eerlijk"]),
    ("Bold", ["Kühn", "Audaz", "Audacieux", "Audace", "Gedurfd"]),
    ("Ruthless", ["Skrupellos", "Implacable", "Impitoyable", "Spietato", "Meedogenloos"]),
    // Engines
    ("You", ["Du", "Tú", "Vous", "Tu", "Jij"]),
    ("Select All", ["Alle auswählen", "Seleccionar todo", "Tout sélectionner", "Seleziona tutto", "Alles selecteren"]),
    ("Clear All", ["Alle abwählen", "Desmarcar todo", "Tout décocher", "Deseleziona", "Alles uit"]),
    (
        "Select all engines listed above.",
        [
            "Alle oben aufgeführten Loks auswählen.",
            "Selecciona todas las locomotoras de la lista.",
            "Cochez toutes les locomotives de la liste.",
            "Seleziona tutte le locomotive in elenco.",
            "Selecteer alle getoonde locomotieven.",
        ],
    ),
    (
        "Clear all engines listed above.",
        [
            "Alle oben aufgeführten Loks abwählen.",
            "Desmarca todas las locomotoras de la lista.",
            "Décochez toutes les locomotives de la liste.",
            "Deseleziona tutte le locomotive in elenco.",
            "Deselecteer alle getoonde locomotieven.",
        ],
    ),
    ("Find", ["Suchen", "Buscar", "Rechercher", "Cerca", "Zoeken"]),
    ("From", ["Quelle", "Origen", "Source", "Origine", "Bron"]),
    ("Cargo", ["Fracht", "Carga", "Fret", "Carico", "Lading"]),
    ("to", ["bis", "a", "à", "a", "tot"]),
    ("Min. Speed", ["Min. Tempo", "Vel. mínima", "Vit. min.", "Vel. minima", "Min. snelheid"]),
    ("Max. Price", ["Max. Preis", "Precio máx.", "Prix max.", "Prezzo max.", "Max. prijs"]),
    ("Any", ["Alle", "Todos", "Tous", "Tutti", "Alle"]),
    ("All Goods", ["Alle Waren", "Toda mercancía", "Toutes marchandises", "Tutte le merci", "Alle goederen"]),
    (
        "Passengers and Mail",
        ["Reisende und Post", "Pasajeros y correo", "Voyageurs et courrier", "Passeggeri e posta", "Reizigers en post"],
    ),
    ("Base Game", ["Grundspiel", "Juego base", "Jeu de base", "Gioco base", "Basisspel"]),
    ("Engine", ["Lokomotive", "Locomotora", "Locomotive", "Locomotiva", "Locomotief"]),
    ("Year", ["Jahr", "Año", "Année", "Anno", "Jaar"]),
    ("Upkeep", ["Wartung", "Mantenimiento", "Entretien", "Manutenzione", "Onderhoud"]),
    (
        "Engines you can buy in this game.",
        [
            "Loks, die du in diesem Spiel kaufen kannst.",
            "Locomotoras que puedes comprar en esta partida.",
            "Locomotives que vous pouvez acheter dans cette partie.",
            "Locomotive che puoi comprare in questa partita.",
            "Locomotieven die je in dit spel kunt kopen.",
        ],
    ),
    (
        "Engines your rivals can buy in this game.",
        [
            "Loks, die deine Gegner kaufen können.",
            "Locomotoras que pueden comprar tus rivales.",
            "Locomotives que vos rivaux peuvent acheter.",
            "Locomotive che i tuoi rivali possono comprare.",
            "Locomotieven die je rivalen kunnen kopen.",
        ],
    ),
    ("Sort by name.", ["Nach Namen sortieren.", "Ordenar por nombre.", "Trier par nom.", "Ordina per nome.", "Sorteer op naam."]),
    (
        "First year on sale.",
        ["Erstes Verkaufsjahr.", "Primer año de venta.", "Première année de vente.", "Primo anno di vendita.", "Eerste verkoopjaar."],
    ),
    ("Top speed.", ["Höchstgeschwindigkeit.", "Velocidad máxima.", "Vitesse maximale.", "Velocità massima.", "Topsnelheid."]),
    (
        "Price of the engine.",
        ["Preis der Lok.", "Precio de la locomotora.", "Prix de la locomotive.", "Prezzo della locomotiva.", "Prijs van de locomotief."],
    ),
    (
        "Maintenance cost.",
        ["Wartungskosten.", "Coste de mantenimiento.", "Coût d’entretien.", "Costo di manutenzione.", "Onderhoudskosten."],
    ),
    (
        "No engines match these filters.",
        [
            "Keine Lok entspricht diesen Filtern.",
            "Ninguna locomotora cumple estos criterios.",
            "Aucune locomotive ne correspond à ces filtres.",
            "Nessuna locomotiva corrisponde ai filtri.",
            "Geen locomotieven voldoen aan deze filters.",
        ],
    ),
    // Right Now
    ("Railroad", ["Bahn", "Compañía", "Compagnie", "Compagnia", "Bedrijf"]),
    (
        "Add cash or take it away.",
        [
            "Geld hinzufügen oder abziehen.",
            "Añade o retira dinero.",
            "Ajoutez ou retirez de l’argent.",
            "Aggiungi o sottrai denaro.",
            "Voeg geld toe of haal het weg.",
        ],
    ),
    ("Renew", ["Überholen", "Renovar", "Rénover", "Rinnova", "Reviseren"]),
    (
        "Makes all engines of this railroad as good as new.",
        [
            "Alle Loks dieser Bahn in Neuzustand versetzen.",
            "Deja como nuevas todas las locomotoras de esta compañía.",
            "Remettez à neuf toutes les locomotives de cette compagnie.",
            "Rimette a nuovo tutte le locomotive della compagnia.",
            "Maak alle locomotieven van dit bedrijf weer als nieuw.",
        ],
    ),
    (
        "All trains are as good as new.",
        [
            "Alle Züge sind wie neu.",
            "Todos los trenes están como nuevos.",
            "Tous les trains sont comme neufs.",
            "Tutti i treni sono come nuovi.",
            "Alle treinen zijn weer als nieuw.",
        ],
    ),
    ("Add Rival", ["Gegner dazu", "Añadir rival", "Ajouter un rival", "Aggiungi rivale", "Rivaal erbij"]),
    (
        "Adds a new rival with a depot in one of the cities.",
        [
            "Neuer Gegner mit einem Depot in einer Stadt.",
            "Añade un rival con un depósito en una ciudad.",
            "Ajoutez un rival avec un dépôt dans une ville.",
            "Aggiunge un rivale con un deposito in una città.",
            "Voeg een rivaal toe met een depot in een stad.",
        ],
    ),
    (
        "{} has joined the game.",
        [
            "{} ist ins Spiel eingestiegen.",
            "{} se ha unido a la partida.",
            "{} a rejoint la partie.",
            "{} è entrato in partita.",
            "{} doet nu mee.",
        ],
    ),
    (
        "There is no room for another rival.",
        [
            "Kein Platz für weitere Gegner.",
            "No hay sitio para otro rival.",
            "Il n’y a plus de place pour un autre rival.",
            "Non c’è spazio per un altro rivale.",
            "Er is geen plaats voor nog een rivaal.",
        ],
    ),
    ("Remove", ["Entfernen", "Eliminar", "Retirer", "Rimuovi", "Verwijderen"]),
    (
        "Removes the selected railroad. Its shareholders are paid for their shares.",
        [
            "Entfernt die gewählte Bahn und zahlt ihre Aktionäre aus.",
            "Elimina la compañía elegida y compensa a sus accionistas.",
            "Supprimez la compagnie choisie et indemnisez ses actionnaires.",
            "Rimuove la compagnia scelta e rimborsa gli azionisti.",
            "Verwijder het gekozen bedrijf en betaal de aandeelhouders uit.",
        ],
    ),
    (
        "{} has left the game.",
        [
            "{} hat das Spiel verlassen.",
            "{} ha salido de la partida.",
            "{} a quitté la partie.",
            "{} ha lasciato la partita.",
            "{} doet niet meer mee.",
        ],
    ),
    ("Take Over", ["Übernehmen", "Absorber", "Racheter", "Acquisisci", "Overnemen"]),
    (
        "Take over the selected railroad. If it is the last rival, you win.",
        [
            "Übernimm die gewählte Bahn. Beim letzten Gegner gewinnst du.",
            "Absorbe la compañía elegida. Si es el último rival, ganas.",
            "Rachetez la compagnie choisie. Si c’est le dernier rival, vous gagnez.",
            "Acquisisci la compagnia scelta. Se è l’ultimo rivale, vinci.",
            "Neem het gekozen bedrijf over. Bij de laatste rivaal win je.",
        ],
    ),
    (
        "You have taken over {}.",
        ["Du hast {} übernommen.", "Has absorbido a {}.", "Vous avez racheté {}.", "Hai acquisito {}.", "Je hebt {} overgenomen."],
    ),
    ("Industry", ["Industrie", "Industria", "Industrie", "Industria", "Industrie"]),
    ("Larger", ["Vergrößern", "Ampliar", "Agrandir", "Ingrandisci", "Vergroten"]),
    (
        "Grows by one level right away.",
        [
            "Wächst sofort um eine Stufe.",
            "Sube un nivel de inmediato.",
            "Augmente immédiatement d’un niveau.",
            "Aumenta subito di un livello.",
            "Groeit direct één niveau.",
        ],
    ),
    ("Smaller", ["Verkleinern", "Reducir", "Réduire", "Riduci", "Verkleinen"]),
    (
        "Shrinks by one level right away.",
        [
            "Schrumpft sofort um eine Stufe.",
            "Baja un nivel de inmediato.",
            "Baisse immédiatement d’un niveau.",
            "Scende subito di un livello.",
            "Krimpt direct één niveau.",
        ],
    ),
    ("Fill Storage", ["Lager füllen", "Llenar almacén", "Remplir le stock", "Riempi deposito", "Voorraad vullen"]),
    (
        "Fills its storage with everything it supplies.",
        [
            "Füllt das Lager mit allen erzeugten Waren.",
            "Llena el almacén con todo lo que produce.",
            "Remplit le stock de tous les biens produits.",
            "Riempie il deposito con tutte le merci prodotte.",
            "Vul de opslag met alle geleverde goederen.",
        ],
    ),
    (
        "The storage of {} is full.",
        [
            "Das Lager von {} ist voll.",
            "El almacén de {} está lleno.",
            "Le stock de {} est plein.",
            "Il deposito di {} è pieno.",
            "De opslag van {} is vol.",
        ],
    ),
    ("News", ["Nachrichten", "Noticias", "Actualités", "Notizie", "Nieuws"]),
    ("News Event", ["Ereignis", "Suceso", "Événement", "Evento", "Gebeurtenis"]),
    (
        "Starts an event that changes the prices of goods or shares.",
        [
            "Löst ein Ereignis aus, das Warenpreise oder Aktienkurse ändert.",
            "Inicia un suceso que altera los precios de bienes o acciones.",
            "Déclenche un événement modifiant les prix des biens ou des actions.",
            "Avvia un evento che modifica i prezzi di merci o azioni.",
            "Start een gebeurtenis die goederenprijzen of aandelenkoersen verandert.",
        ],
    ),
    (
        "The newspaper appears when you close this window.",
        [
            "Die Zeitung erscheint nach dem Schließen dieses Fensters.",
            "El periódico aparecerá al cerrar esta ventana.",
            "Le journal paraît à la fermeture de cette fenêtre.",
            "Il giornale apparirà alla chiusura della finestra.",
            "De krant verschijnt zodra je dit venster sluit.",
        ],
    ),
    ("Mayor Offer", ["Stadtauftrag", "Oferta municipal", "Offre du maire", "Offerta sindaco", "Stadsopdracht"]),
    (
        "A mayor offers cash to the first railroad that delivers the goods.",
        [
            "Ein Bürgermeister belohnt die erste Bahn, die die Waren liefert.",
            "Un alcalde ofrece dinero a la primera compañía que entregue la mercancía.",
            "Un maire récompense la première compagnie qui livre les marchandises.",
            "Un sindaco premia la prima compagnia che consegna le merci.",
            "Een burgemeester betaalt het eerste bedrijf dat de goederen levert.",
        ],
    ),
    (
        "You have an offer from a mayor.",
        [
            "Ein Bürgermeister hat dir ein Angebot gemacht.",
            "Tienes una oferta de un alcalde.",
            "Un maire vous fait une offre.",
            "Hai un’offerta da un sindaco.",
            "Je hebt een aanbod van een burgemeester.",
        ],
    ),
    (
        "No mayor has an offer right now.",
        [
            "Zurzeit gibt es keine Angebote von Bürgermeistern.",
            "Ahora no hay ofertas de alcaldes.",
            "Aucun maire ne propose d’offre pour le moment.",
            "Al momento non ci sono offerte dai sindaci.",
            "Er zijn nu geen aanbiedingen van burgemeesters.",
        ],
    ),
    ("Patent", ["Patent", "Patente", "Brevet", "Brevetto", "Octrooi"]),
    (
        "Puts a patent up for auction.",
        [
            "Versteigert ein Patent.",
            "Subasta una patente.",
            "Met un brevet aux enchères.",
            "Mette un brevetto all’asta.",
            "Veil een octrooi.",
        ],
    ),
    (
        "The auction starts when you close this window.",
        [
            "Die Auktion beginnt nach dem Schließen dieses Fensters.",
            "La subasta comenzará al cerrar esta ventana.",
            "Les enchères débutent à la fermeture de cette fenêtre.",
            "L’asta inizierà alla chiusura della finestra.",
            "De veiling begint zodra je dit venster sluit.",
        ],
    ),
    (
        "No patents are available right now.",
        [
            "Derzeit sind keine Patente verfügbar.",
            "Ahora no hay patentes disponibles.",
            "Aucun brevet disponible pour le moment.",
            "Nessun brevetto disponibile al momento.",
            "Er zijn nu geen octrooien beschikbaar.",
        ],
    ),
    ("Time", ["Zeit", "Tiempo", "Temps", "Tempo", "Tijd"]),
    ("Skip a Month", ["+ 1 Monat", "+ 1 mes", "+ 1 mois", "+ 1 mese", "+ 1 maand"]),
    ("Skip a Year", ["+ 1 Jahr", "+ 1 año", "+ 1 an", "+ 1 anno", "+ 1 jaar"]),
    ("Skip 5 Years", ["+ 5 Jahre", "+ 5 años", "+ 5 ans", "+ 5 anni", "+ 5 jaar"]),
    ("Skip 10 Years", ["+ 10 Jahre", "+ 10 años", "+ 10 ans", "+ 10 anni", "+ 10 jaar"]),
    ("Skip 25 Years", ["+ 25 Jahre", "+ 25 años", "+ 25 ans", "+ 25 anni", "+ 25 jaar"]),
    (
        "Skips ahead in time. You won't bid in auctions or see news from that period.",
        [
            "Überspringt Zeit. Du verpasst Auktionen und Nachrichten aus diesem Zeitraum.",
            "Avanza el tiempo. No pujarás ni verás las noticias de ese periodo.",
            "Avance dans le temps. Vous manquerez les enchères et les nouvelles de cette période.",
            "Avanza nel tempo. Non parteciperai alle aste né vedrai le notizie del periodo.",
            "Sla tijd over. Je mist de veilingen en het nieuws uit die periode.",
        ],
    ),
    ("Routing", ["Streckenwahl", "Rutas", "Itinéraires", "Percorsi", "Routekeuze"]),
    (
        "Unlimited money for you",
        [
            "Unbegrenzt Geld für dich",
            "Dinero ilimitado para ti",
            "Argent illimité pour vous",
            "Denaro illimitato per te",
            "Onbeperkt geld voor jou",
        ],
    ),
    (
        "The game is over.",
        ["Das Spiel ist vorbei.", "La partida ha terminado.", "La partie est terminée.", "La partita è finita.", "Het spel is afgelopen."],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{both, code, plain, speak, tr};
    use crate::rules::{self, Kind};

    #[test]
    fn all_rule_rows_and_choices_have_complete_translations() {
        for language in 0..LANGUAGES.len() - 1 {
            let labels = dictionary(language);
            assert_eq!(labels.len(), TEXT.len(), "duplicate editor label");
            for (key, label) in &labels {
                assert!(!label.trim().is_empty(), "{key}");
                assert_eq!(key.matches("{}").count(), label.matches("{}").count(), "{key}");
            }
            for row in rules::rows() {
                assert!(labels.contains_key(row.label), "{}", row.label);
                assert!(labels.contains_key(row.about), "{}", row.about);
                if let Kind::Choice(choices, _) = row.kind {
                    for &choice in choices {
                        // Normal is provided by the original game.
                        assert!(choice == "Normal" || labels.contains_key(choice), "{choice}");
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "needs the original game"]
    fn editor_text_and_tooltips_are_scoped_to_the_window() {
        let install = crate::world::install_dir();
        for (language, &(pack, _)) in LANGUAGES[1..].iter().enumerate() {
            speak(&install, pack);
            if code() != pack {
                continue;
            }
            let reset = tr("Reset").into_owned();
            {
                let _editor = editor();
                for (key, label) in dictionary(language) {
                    assert_eq!(tr(key), label, "{pack}: {key}");
                    assert_eq!(both("", key).1, label, "{pack}: {key}");
                }
                assert_eq!(rules::PAGES[0].1[0].label, "Starting Cash");
                let Kind::Two(scale, _) = rules::PAGES[0].1[0].kind else { unreachable!() };
                assert_eq!(scale.said(1.5), "x 1,5");
                let title = tr("Player Maps").into_owned();
                {
                    let _raw = plain();
                    assert_eq!(tr("Player Maps"), "Player Maps");
                }
                assert_eq!(tr("Player Maps"), title);
                if pack == "DEU" {
                    assert_eq!(filled("{} years", 3), "3 Jahre");
                    assert_eq!(filled("Do you want to delete the rules \"{}\"?", "World"), "Möchtest du die Regeln „World“ löschen?");
                    assert_eq!(tr("Reset"), "Zurücksetzen");
                }
            }
            assert_eq!(tr("Reset"), reset);
        }
    }
}
