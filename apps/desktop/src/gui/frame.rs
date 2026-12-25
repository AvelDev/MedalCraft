//! The picture that the player or the editor shows, saved among the screenshots.
use super::Gui;
use medalcraft_engine::Command;

impl Gui {
    pub(super) fn save_frame(&mut self) {
        if self.viewer.info().is_none() {
            return; // still loading or damaged
        }
        let id = self.editing_id().unwrap_or_else(|| self.place().clip);
        // The editor may show the whole picture while the crop is being set.
        let edit = self.live().unwrap_or_else(|| self.viewer.edit.clone());
        self.send(Command::SaveFrame {
            id,
            edit: Box::new(edit),
            at_ms: (self.viewer.position * 1000.0) as u64,
        });
    }
}
