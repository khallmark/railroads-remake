//! Supply a save produced by the iPad smoke run. Never commit player data.
use smr_game::{game::Game, world::World};

#[test]
#[ignore = "needs the original game and SMR_IPAD_SAVE from the simulator"]
fn desktop_continues_the_ipad_line() {
    let install = smr_game::locate::game_dir().expect("game data");
    let path = std::path::PathBuf::from(std::env::var_os("SMR_IPAD_SAVE").expect("simulator save"));
    let (folder, layout) = Game::saved_map(&install, &path).unwrap();
    let mut game = Game::load_game(World::load_layout(&install, &folder, layout).unwrap(), &path).unwrap();
    assert_eq!(game.net.stations.len(), 2);
    assert_eq!(game.trains.len(), 1);
    assert!(game.players[0].delivered.iter().any(|&n| n > 0));
    let arrivals = game.trains[0].arrivals;
    for _ in 0..20_000 {
        game.step();
        if game.trains[0].arrivals > arrivals {
            return;
        }
    }
    panic!("the imported train never arrived again");
}
