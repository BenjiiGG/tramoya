//! El hilo del estudio, con motor simulado.

use tramoya_core::*;
use tramoya_engine::FakeEngine;

#[test]
fn the_state_is_ready_when_the_answer_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { data: dir.path().to_owned() };
    let (studio, thread) =
        spawn(move || Studio::open(Box::new(FakeEngine::new().0), None, Box::new(MemorySecrets::default()), paths));
    for i in 0..300 {
        let name = format!("Proyecto {i}");
        studio.send(Command::UpdateProject { name: Some(name.clone()), fps: None }).recv().unwrap().unwrap();
        assert_eq!(studio.snapshot().project.name, name);
    }
    studio.quit();
    thread.join().unwrap();
}
