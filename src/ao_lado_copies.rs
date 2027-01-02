//! O Windows por baixo de `ao_lado::copies`: os discos, a pasta de cada pessoa e as tarefas agendadas.

use ao_lado::{
    copies::{task_from, volume_from, Shelves, Task, Volume, DISKS, TASKS},
    system_command::output,
};
use hbb_common::log;
use std::{fs::Metadata, os::windows::fs::MetadataExt, path::PathBuf, time::Duration};
use windows::{
    core::HSTRING,
    Win32::{
        Storage::FileSystem::{
            GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        },
        System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN},
    },
};

const LIMIT: Duration = Duration::from_secs(40);
/// `DRIVE_REMOVABLE` e `DRIVE_FIXED`. O de rede é o 4, e o CD, o 5.
const HERE: [u32; 2] = [2, 3];

pub struct WindowsShelves;

fn powershell(script: &str) -> Option<String> {
    let args = ["-NoProfile", "-NonInteractive", "-Command", script];
    output("powershell.exe", &args, LIMIT)
}

impl Shelves for WindowsShelves {
    fn volumes(&self) -> Vec<Volume> {
        let text = powershell(DISKS).unwrap_or_default();
        let known: Vec<_> = text.lines().filter_map(volume_from).collect();
        // SAFETY: só devolve um número.
        let letters = unsafe { GetLogicalDrives() };
        (b'A'..=b'Z')
            .enumerate()
            .filter(|(at, _)| letters & (1 << at) != 0)
            .map(|(_, letter)| PathBuf::from(format!("{}:\\", char::from(letter))))
            .filter(|root| {
                let root = HSTRING::from(root.as_os_str());
                // SAFETY: o texto vive até o fim da chamada, e termina em zero.
                HERE.contains(&unsafe { GetDriveTypeW(&root) })
            })
            .map(|root| {
                let found = known.iter().find(|volume| volume.root == root).cloned();
                found.unwrap_or(Volume {
                    root,
                    disk: None,
                    usb: false,
                    system: false,
                })
            })
            .collect()
    }

    fn people(&self) -> Vec<PathBuf> {
        let mut all = crate::ao_lado_tune::people();
        all.extend(std::env::var_os("PUBLIC").map(PathBuf::from));
        all
    }

    fn tasks(&self) -> Option<Vec<Task>> {
        Some(powershell(TASKS)?.lines().filter_map(task_from).collect())
    }

    fn calm(&self) {
        // SAFETY: vale só para esta linha, que termina com a procura.
        let asked = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        if asked.is_err() {
            log::warn!("Ao Lado: a procura de cópias anda na prioridade de sempre");
        }
    }

    fn is_elsewhere(&self, data: &Metadata) -> bool {
        let cloud = FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0;
        data.file_attributes() & cloud != 0
    }
}
