//! Opening folders, files and links (spec: "crates/core owns every process"): the UI asks
//! with [`OpenTarget`] and the core starts Explorer, the editor or the browser.

use std::ffi::{OsStr, OsString};

use super::Core;
use crate::api::{NoticeLevel, OpenTarget};
use crate::platform::windows::shell_open;

impl Core {
    /// Opens a folder, file or address with the program Windows or Settings picks.
    ///
    /// * `target` - what to open.
    pub(super) fn open(&mut self, target: OpenTarget) {
        if self.refuses_start_while_closing("An Open") {
            return;
        }
        let result = match &target {
            OpenTarget::Folder(folder) => shell_open(folder.as_os_str(), None),
            OpenTarget::ShowInFolder(path) => {
                let mut parameters = OsString::from("/select,\"");
                parameters.push(path.as_os_str());
                parameters.push("\"");
                let explorer = crate::platform::windows::windows_program("explorer.exe");
                shell_open(explorer.as_os_str(), Some(&parameters))
            }
            OpenTarget::InEditor(path) => {
                let editor = self.settings.editor.trim();
                if editor.is_empty() {
                    shell_open(path.as_os_str(), None)
                } else {
                    let mut parameters = OsString::from("\"");
                    parameters.push(path.as_os_str());
                    parameters.push("\"");
                    shell_open(OsStr::new(editor), Some(&parameters))
                }
            }
            OpenTarget::Url(address) => {
                if address.starts_with("http://") || address.starts_with("https://") {
                    shell_open(OsStr::new(address), None)
                } else {
                    Err(std::io::Error::other(format!(
                        "{address} is not a web address."
                    )))
                }
            }
        };
        if let Err(error) = result {
            self.notify(NoticeLevel::Error, format!("Cannot open it. {error}"));
        }
    }
}
