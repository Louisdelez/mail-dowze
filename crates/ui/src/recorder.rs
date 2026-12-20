//! Message vocal : enregistré par le moteur web, donc de la même façon sur ordinateur et téléphone.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;
use maildowze_core::OutgoingFile;
use serde::Deserialize;

use crate::icons::{Icon, SEND, TRASH};
use crate::state::State;

const SCRIPT: &str = r#"
let stream;
try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: true });
} catch (error) {
    return dioxus.send({ failed: error.name || 'inconnu' });
}
const formats = ['audio/mp4', 'audio/ogg;codecs=opus', 'audio/webm;codecs=opus'];
const mimeType = formats.find((f) => MediaRecorder.isTypeSupported(f));
const recorder = new MediaRecorder(stream, { mimeType, audioBitsPerSecond: 48000 });
const parts = [];
recorder.ondataavailable = (event) => parts.push(event.data);
const stopped = new Promise((resolve) => (recorder.onstop = resolve));
recorder.start(1000);
dioxus.send({ started: true });
const keep = await dioxus.recv();
recorder.stop();
await stopped;
stream.getTracks().forEach((track) => track.stop());
if (!keep) return;
const blob = new Blob(parts, { type: recorder.mimeType });
const reader = new FileReader();
reader.onload = () => dioxus.send({ mime: blob.type, content: reader.result.split(',')[1] || '' });
reader.readAsDataURL(blob);
await new Promise((resolve) => setTimeout(resolve, 5000));
"#;

#[derive(Deserialize)]
#[serde(untagged)]
enum News {
    Failed { failed: String },
    Started { started: bool },
    Done { mime: String, content: String },
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Asking,
    Running,
    Closing,
}

#[component]
pub fn Recorder(done: Callback<Option<OutgoingFile>>) -> Element {
    let mut state = use_context::<State>();
    let mut step = use_signal(|| Step::Asking);
    let mut seconds = use_signal(|| 0_u32);
    let eval = use_hook(|| document::eval(SCRIPT));

    use_future(move || async move {
        let mut eval = eval;
        loop {
            match eval.recv::<News>().await {
                Ok(News::Started { started: true }) => step.set(Step::Running),
                Ok(News::Done { mime, content }) => {
                    let mime = mime.split(';').next().unwrap_or_default().to_owned();
                    let content = STANDARD.decode(content).unwrap_or_default();
                    let file = (!content.is_empty()).then(|| OutgoingFile {
                        name: format!("Message vocal.{}", extension(&mime)),
                        mime,
                        content: Arc::new(content),
                    });
                    return done.call(file);
                }
                Ok(News::Started { .. }) => {}
                Ok(News::Failed { failed }) => {
                    state.notice.set(Some(explain(&failed)));
                    return done.call(None);
                }
                Err(_) => return done.call(None),
            }
        }
    });
    use_future(move || async move {
        let mut clock =
            document::eval("setInterval(() => dioxus.send(1), 1000); await new Promise(() => {});");
        while clock.recv::<u32>().await.is_ok() {
            if step() == Step::Running {
                seconds += 1;
            }
        }
    });

    // Changer de conversation referme aussi le micro.
    use_drop(move || {
        let _ = eval.send(false);
    });

    let mut finish = move |keep: bool| {
        if step() != Step::Closing {
            let is_running = step() == Step::Running;
            step.set(Step::Closing);
            let _ = eval.send(keep && is_running);
        }
        if !keep {
            done.call(None);
        }
    };

    rsx! {
        div { class: "composer-line recorder", role: "group", "aria-label": "Message vocal",
            button {
                class: "icon-button filled",
                "aria-label": "Jeter cet enregistrement",
                onclick: move |_| finish(false),
                Icon { path: TRASH }
            }
            div { class: "message-pill",
                span { class: "recording-dot", "data-on": step() == Step::Running }
                span { class: "recording-time", role: "timer",
                    if step() == Step::Asking {
                        "Ouverture du micro…"
                    } else {
                        "{seconds() / 60}:{seconds() % 60:02}"
                    }
                }
                button {
                    class: "send",
                    "aria-label": "Envoyer le message vocal",
                    disabled: step() != Step::Running,
                    onclick: move |_| finish(true),
                    Icon { path: SEND }
                }
            }
        }
    }
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "audio/mp4" => "m4a",
        "audio/ogg" => "ogg",
        _ => "webm",
    }
}

fn explain(error: &str) -> String {
    match error {
        "NotAllowedError" => {
            "Le micro est bloqué. Autorise Mail Dowze dans les réglages de confidentialité de l'ordinateur."
        }
        "NotFoundError" => "Aucun micro trouvé.",
        _ => "L'enregistrement n'est pas possible sur cet ordinateur.",
    }
    .to_owned()
}
