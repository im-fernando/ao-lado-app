//! O Windows por baixo de `ao_lado::update`: baixa e entrega ao instalador que já vem no programa.

use ao_lado::update::{self, Installer, Offer};
use hbb_common::log;
use std::time::Duration;

/// O número da geração no GitHub. Programa feito à mão não tem, e por isso não se troca sozinho.
const BUILD: Option<&str> = option_env!("AO_LADO_BUILD");

pub struct WindowsInstaller;

impl Installer for WindowsInstaller {
    fn build(&self) -> u64 {
        if !crate::platform::is_installed() {
            return 0;
        }
        BUILD.and_then(|b| b.parse().ok()).unwrap_or(0)
    }

    fn idle(&self) -> bool {
        crate::updater::has_no_active_conns()
    }

    fn install(&mut self, api: &str, authorization: &str, offer: &Offer) -> Result<(), String> {
        let path = std::env::temp_dir().join(format!("ao-lado-{}.exe", offer.build));
        let done = download(api, authorization, offer, &path).and_then(|()| {
            // Baixar demora: alguém pode ter entrado neste meio-tempo.
            if !self.idle() {
                return Err("Alguém começou a usar o computador. Fica para depois.".to_owned());
            }
            launch(&path.to_string_lossy(), offer)
        });
        let _ = std::fs::remove_file(&path);
        done
    }
}

fn download(
    api: &str,
    authorization: &str,
    offer: &Offer,
    path: &std::path::Path,
) -> Result<(), String> {
    let mut reply = reqwest::blocking::Client::builder()
        .use_rustls_tls()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        // Internet de posto é lenta, e o programa tem uns 30 MB.
        .timeout(Duration::from_secs(20 * 60))
        .build()
        .and_then(|client| {
            client
                .get(format!("{api}/api/devices/updates/{}", offer.build))
                .header("authorization", authorization)
                .send()
        })
        .and_then(|reply| reply.error_for_status())
        .map_err(|e| format!("Não deu para baixar a atualização: {}", e.without_url()))?;
    update::save(offer, &mut reply, path)
}

/// O instalador confere de novo, numa cópia em pasta que só o sistema escreve.
fn launch(path: &str, offer: &Offer) -> Result<(), String> {
    let told = |e: hbb_common::anyhow::Error| format!("O Windows não abriu a atualização: {e}");
    let session = crate::platform::get_current_process_session_id()
        .ok_or("O Windows não disse em que sessão estamos.")?;
    let file =
        crate::platform::copy_and_verify_update_file_sha256(path, &offer.sha256).map_err(told)?;
    let command = file.path_str().map(|exe| format!("\"{exe}\" --update"));
    let started = command.and_then(|c| crate::platform::launch_privileged_process(session, &c));
    match started {
        Ok(handle) if !handle.is_null() => {
            log::info!("Ao Lado: instalando a versão {}", offer.build);
            unsafe { winapi::um::handleapi::CloseHandle(handle) };
            Ok(())
        }
        Ok(_) => {
            file.cleanup();
            Err("O Windows não abriu a atualização.".to_owned())
        }
        Err(e) => {
            file.cleanup();
            Err(told(e))
        }
    }
}
