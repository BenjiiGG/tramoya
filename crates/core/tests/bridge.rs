//! El canal local de verdad, de proceso a proceso lógico, con motor simulado.

use std::time::Duration;

use tramoya_core::*;
use tramoya_engine::FakeEngine;

#[test]
fn the_local_channel_follows_the_switch() {
    // SAFETY: es la única prueba de este ejecutable, así que no hay más hilos
    // leyendo variables de entorno.
    unsafe { std::env::set_var(bridge::CHANNEL_ENV, format!("prueba{}", std::process::id())) };
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_owned();
    let (handle, thread) = spawn(move || {
        let (engine, _) = FakeEngine::new();
        Studio::open(Box::new(engine), None, Box::new(MemorySecrets::default()), Paths { data })
    });

    let off = bridge::call("trm_x", &Command::GetStatus).unwrap_err();
    assert_eq!(off.code, ErrorCode::AssistantAccessOff);

    let add = Admin::AddClient { name: "Prueba".into(), permissions: Permissions::default() };
    let Ok(AdminReply::Token { client, token }) = handle.admin(add) else { panic!() };
    let status = retry(|| bridge::call(&token, &Command::GetStatus));
    assert_eq!(status["recording"]["state"], "idle");
    assert_eq!(status["your_permissions"]["stream"], false);
    assert_eq!(bridge::call("trm_x", &Command::GetStatus).unwrap_err().code, ErrorCode::Unauthorized);

    // Varias peticiones a la vez, cada una por su conexión.
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| bridge::call(&token, &Command::ListScenes).unwrap());
        }
    });

    // Una pregunta respondida mientras el asistente espera.
    let asking = {
        let token = token.clone();
        std::thread::spawn(move || bridge::call(&token, &Command::CapturePreview { scene: None }))
    };
    let question = retry(|| handle.snapshot().confirmations.first().cloned().ok_or(()));
    handle.fire_admin(Admin::Resolve { confirmation: question.id, decision: Decision::Allow });
    assert!(asking.join().unwrap().unwrap()["png_base64"].is_string());

    assert!(handle.admin(Admin::RevokeClient(client)).is_ok());
    assert_eq!(bridge::call(&token, &Command::GetStatus).unwrap_err().code, ErrorCode::Unauthorized);
    assert!(handle.admin(Admin::SetAssistantsEnabled(false)).is_ok());
    retry(|| match bridge::call(&token, &Command::GetStatus) {
        Err(e) if e.code == ErrorCode::AssistantAccessOff && e.message.contains("abierta") => Ok(()),
        _ => Err(()),
    });
    handle.quit();
    thread.join().unwrap();
}

fn retry<T, E: std::fmt::Debug>(mut f: impl FnMut() -> Result<T, E>) -> T {
    for _ in 0..60 {
        if let Ok(value) = f() {
            return value;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f().unwrap()
}
