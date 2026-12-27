//! The account in the community. Independent of the recorder: whatever happens to the
//! server, only this section of the settings shows it. Nothing is sent before the user
//! opens the section with a session, or signs in.
use super::{Account as View, App, Form, Gui, MainWindow, lang::tr, post, text, with};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    imageops,
};
use medalcraft_core::community::{
    Account, Application, Community, CommunityError, CommunityResult,
};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::{future::Future, io::Cursor, path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

/// Shown to the user; the server knows it by the name in the first line.
const TERMS: &str = include_str!("../../assets/terms.txt");
const AVATAR_SIDE: u32 = 256;
/// As in server/src/rules.ts.
const AVATAR_BYTES: usize = 40 * 1024;

fn terms_version() -> &'static str {
    let first = TERMS.lines().next().unwrap_or_default();
    first
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map_or("", |(version, _)| version)
}

#[derive(Default)]
pub struct Session {
    server: Option<Arc<dyn Community>>,
    /// Answers for an older server are ignored.
    visit: u32,
    cancel: CancellationToken,
}

impl Gui {
    fn view(&self) -> View<'_> {
        self.ui.global::<View>()
    }

    fn account_state(&self, state: &str) {
        self.view().set_state(state.into());
    }

    /// The address or the project is new, also at the start.
    pub(super) fn change_server(&mut self) {
        self.account.cancel.cancel();
        self.account.visit += 1;
        self.account.server = None;
        self.forget_account();
        let view = self.view();
        view.set_terms_text(TERMS.trim_end().into());
        view.set_busy(false);
        view.set_problem(SharedString::default());
        let community = &self.settings.community;
        let (_, address) = community.server.split_once("://").unwrap_or_default();
        view.set_server(address.split('/').next().unwrap_or_default().into());
        let built = medalcraft_runtime::community(&self.settings, &self.config_path);
        self.account.server = built.unwrap_or_else(|e| {
            view.set_problem(text::translate(&e.to_string()).into());
            None
        });
        self.account_state(match &self.account.server {
            Some(_) => "out",
            None if community.is_set() => "missing",
            None => "off",
        });
        self.forget_friends();
        self.follow_status();
        if self.ui.global::<App>().get_view() == "settings"
            && self.ui.global::<Form>().get_section() == "account"
        {
            self.open_account();
        }
    }

    /// What belongs to the person who was signed in.
    fn forget_account(&mut self) {
        self.forget_friends();
        let view = self.view();
        view.set_nick(SharedString::default());
        view.set_initial(SharedString::default());
        view.set_new_nick(SharedString::default());
        view.set_invite(SharedString::default());
        view.set_adult(false);
        view.set_agreed(false);
        view.set_has_avatar(false);
        view.set_avatar(Image::default());
    }

    pub(super) fn has_server(&self) -> bool {
        self.account.server.is_some()
    }

    pub(super) fn server(&self) -> Option<Arc<dyn Community>> {
        self.account.server.clone()
    }

    fn ask<T: Send + 'static, F>(
        &self,
        question: impl FnOnce(Arc<dyn Community>) -> F,
        then: impl FnOnce(&mut Gui, CommunityResult<T>) + Send + 'static,
    ) where
        F: Future<Output = CommunityResult<T>> + Send + 'static,
    {
        self.view().set_busy(true);
        self.view().set_problem(SharedString::default());
        self.ask_quietly(question, |g, answer| {
            g.view().set_busy(false);
            then(g, answer);
        });
    }

    /// Ask the server in the background, then continue on the UI thread.
    pub(super) fn ask_quietly<T: Send + 'static, F>(
        &self,
        question: impl FnOnce(Arc<dyn Community>) -> F,
        then: impl FnOnce(&mut Gui, CommunityResult<T>) + Send + 'static,
    ) where
        F: Future<Output = CommunityResult<T>> + Send + 'static,
    {
        let Some(server) = &self.account.server else {
            return;
        };
        let visit = self.account.visit;
        let question = question(Arc::clone(server));
        self.runtime.spawn(async move {
            let answer = question.await;
            post(move |g| {
                if g.account.visit == visit {
                    then(g, answer);
                }
            });
        });
    }

    fn open_account(&mut self) {
        if self.view().get_state() == "out" && !self.view().get_busy() {
            self.load_account(false);
        }
    }

    /// `expected`: a missing session is a problem to tell about.
    fn load_account(&mut self, expected: bool) {
        self.account_state("loading");
        self.ask(
            |c| async move {
                if c.signed_in()? {
                    c.account().await.map(Some)
                } else {
                    Ok(None)
                }
            },
            move |g, answer| match answer {
                Ok(Some(account)) => g.show_account(account),
                Ok(None) if !expected => g.account_state("out"),
                Ok(None) => g.account_problem(&CommunityError::SignedOut),
                Err(e) => g.account_problem(&e),
            },
        );
    }

    fn show_account(&mut self, account: Account) {
        let view = self.view();
        match account {
            Account::New { suggested_nick } => {
                view.set_new_nick(suggested_nick.into());
                self.account_state("new");
            }
            Account::Active { nick, has_avatar } => {
                let initial: String = nick.chars().take(1).collect();
                view.set_initial(initial.to_uppercase().into());
                view.set_invite(SharedString::default());
                view.set_new_nick(nick.as_str().into());
                view.set_nick(nick.into());
                self.account_state("active");
                if !has_avatar {
                    view.set_has_avatar(false);
                } else if !view.get_has_avatar() {
                    self.ask(
                        |c| async move { c.avatar().await },
                        |g, picture| match picture {
                            Ok(jpeg) => g.show_avatar(&jpeg),
                            Err(e) => g.account_problem(&e),
                        },
                    );
                }
            }
        }
    }

    fn show_avatar(&self, jpeg: &[u8]) {
        match round(jpeg) {
            Some(picture) => {
                self.view().set_avatar(picture);
                self.view().set_has_avatar(true);
            }
            None => tracing::warn!("the picture from the server is damaged"),
        }
    }

    pub(super) fn account_problem(&mut self, e: &CommunityError) {
        tracing::info!(error = %e, "community");
        if e.is_gone() {
            self.end_account();
            self.account_state("out");
        } else if self.view().get_state() == "loading" {
            self.account_state("problem");
        }
        self.view().set_problem(text::community(e).into());
    }

    /// The switch of the status belonged to that person.
    fn end_account(&mut self) {
        self.keep_status_switch(false);
        self.forget_account();
    }

    fn sign_in(&mut self) {
        self.account.cancel = CancellationToken::new();
        let cancel = self.account.cancel.clone();
        self.account_state("browser");
        self.ask(
            |c| async move { c.sign_in(cancel).await },
            |g, answer| match answer {
                Ok(()) => {
                    // The browser covers the application.
                    g.show_window();
                    g.load_account(true);
                }
                Err(e) => {
                    g.account_state("out");
                    g.account_problem(&e);
                }
            },
        );
    }

    fn join(&mut self) {
        let view = self.view();
        let agreed = view.get_agreed();
        let application = Application {
            nick: view.get_new_nick().trim().to_owned(),
            invite: view.get_invite().trim().to_owned(),
            adult: view.get_adult(),
            terms: if agreed { terms_version() } else { "" }.into(),
        };
        self.ask(
            |c| async move { c.join(&application).await },
            |g, answer| g.changed_account(answer, tr!("The account is ready.")),
        );
    }

    fn changed_account(&mut self, answer: CommunityResult<Account>, done: &str) {
        match answer {
            Ok(account) => {
                self.show_account(account);
                self.toast("ok", done, None);
            }
            Err(e) => self.account_problem(&e),
        }
    }

    fn rename_account(&mut self) {
        let view = self.view();
        let nick = view.get_new_nick().trim().to_owned();
        if nick.is_empty() || view.get_busy() || view.get_nick() == nick.as_str() {
            return;
        }
        self.ask(
            |c| async move { c.rename(&nick).await },
            |g, answer| g.changed_account(answer, tr!("Nickname changed.")),
        );
    }

    fn send_avatar(&mut self, file: &Path) {
        let file = file.to_owned();
        self.ask(
            |c| async move {
                let jpeg = tokio::task::spawn_blocking(move || shrink(&file)).await;
                let jpeg = jpeg.ok().flatten();
                let jpeg = jpeg.ok_or_else(|| CommunityError::Refused("avatar_invalid".into()))?;
                c.set_avatar(Some(&jpeg)).await?;
                Ok(jpeg)
            },
            |g, answer| match answer {
                Ok(jpeg) => g.show_avatar(&jpeg),
                Err(e) => g.account_problem(&e),
            },
        );
    }

    fn remove_avatar(&mut self) {
        self.ask(
            |c| async move { c.set_avatar(None).await },
            |g, answer| g.changed_account(answer, tr!("Picture removed.")),
        );
    }

    fn export_account(&mut self) {
        self.ask(
            |c| async move { c.export().await },
            |g, answer| match answer {
                Ok(json) => save_export(json),
                Err(e) => g.account_problem(&e),
            },
        );
    }

    fn sign_out(&mut self) {
        let presence = self.take_presence();
        self.ask(
            |c| async move {
                // While there is still a session for it.
                if let Some(presence) = presence {
                    presence.stop().await;
                }
                c.sign_out().await
            },
            |g, answer| {
                g.end_account();
                g.account_state("out");
                match answer {
                    Ok(()) | Err(CommunityError::SignedOut) => {
                        g.toast("ok", tr!("Signed out."), None);
                    }
                    Err(e @ CommunityError::Local(_)) => g.account_problem(&e),
                    Err(_) => g.toast(
                        "info",
                        tr!("Signed out on this computer. The server does not answer, so the session there expires by itself."),
                        None,
                    ),
                }
            },
        );
    }

    fn ask_to_delete(&mut self) {
        if self.view().get_state() == "new" {
            self.delete_account();
            return;
        }
        let text = tr!(
            "The profile and the picture disappear at once, the rest of the data within 24 hours. This cannot be undone. The clips on this computer stay."
        );
        self.dialog("delete-account", Vec::new(), "", text);
    }

    pub(super) fn delete_account(&mut self) {
        let presence = self.take_presence();
        self.ask(
            |c| async move {
                // A late signal would come after the removal.
                if let Some(presence) = presence {
                    presence.stop().await;
                }
                c.delete().await
            },
            |g, answer| match answer {
                Ok(()) => {
                    g.end_account();
                    g.account_state("out");
                    g.toast("ok", tr!("Account deleted from the server."), None);
                }
                Err(e) => {
                    g.account_problem(&e);
                    g.follow_status();
                }
            },
        );
    }
}

/// Upright, square and small. A new file also has no metadata of the old one.
fn shrink(file: &Path) -> Option<Vec<u8>> {
    let reader = ImageReader::open(file).ok()?.with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    picture.apply_orientation(orientation);
    let picture = picture.resize_to_fill(AVATAR_SIDE, AVATAR_SIDE, imageops::FilterType::Lanczos3);
    // JPEG has no transparency; the application is dark.
    let dark = image::Rgba([32, 32, 39, 255]);
    let mut flat = image::RgbaImage::from_pixel(AVATAR_SIDE, AVATAR_SIDE, dark);
    imageops::overlay(&mut flat, &picture.to_rgba8(), 0, 0);
    let flat = DynamicImage::ImageRgba8(flat).to_rgb8();
    [85, 70, 50, 30].into_iter().find_map(|quality| {
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, quality);
        encoder.encode_image(&flat).ok()?;
        (bytes.len() <= AVATAR_BYTES).then_some(bytes)
    })
}

/// Cut to a circle, because the renderer does not clip pictures to one.
fn round(jpeg: &[u8]) -> Option<Image> {
    let mut reader = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?.to_rgba8();
    let (width, height) = picture.dimensions();
    let radius = width.min(height) as f32 / 2.0;
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - width as f32 / 2.0;
        let dy = y as f32 + 0.5 - height as f32 / 2.0;
        let inside = (radius - dx.hypot(dy)).clamp(0.0, 1.0);
        pixel.0[3] = (inside * 255.0) as u8;
    }
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&picture, width, height);
    Some(Image::from_rgba8(buffer))
}

fn pick_avatar() {
    let task = async {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Photo"))
            .add_filter(tr!("Picture"), &["jpg", "jpeg", "png", "webp"])
            .pick_file()
            .await;
        if let Some(file) = file {
            with(|g| g.send_avatar(file.path()));
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

fn save_export(json: String) {
    let task = async move {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Account data"))
            .set_file_name("medalcraft-account.json")
            .add_filter("JSON", &["json"])
            .save_file()
            .await;
        let Some(file) = file else { return };
        let saved = std::fs::write(file.path(), json);
        with(|g| match saved {
            Ok(()) => g.toast("ok", tr!("Account data saved."), None),
            Err(e) => g.problem(&tr!("File not saved: {why}", why = e)),
        });
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

pub fn connect(ui: &MainWindow) {
    let view = ui.global::<View>();
    // Called while the section is being made: change it afterwards.
    view.on_opened(|| post(Gui::open_account));
    view.on_retry(|| with(|g| g.load_account(true)));
    view.on_sign_in(|| with(Gui::sign_in));
    view.on_cancel(|| with(|g| g.account.cancel.cancel()));
    view.on_join(|| with(Gui::join));
    view.on_rename(|| with(Gui::rename_account));
    view.on_pick_avatar(pick_avatar);
    view.on_remove_avatar(|| with(Gui::remove_avatar));
    view.on_export(|| with(Gui::export_account));
    view.on_sign_out(|| with(Gui::sign_out));
    view.on_remove(|| with(Gui::ask_to_delete));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terms_have_a_version_and_say_that_they_are_a_draft() {
        assert_eq!(terms_version(), "draft-3");
        assert!(TERMS.starts_with("DRAFT"));
    }

    #[test]
    fn pictures_become_small_and_square() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        // Noise is the hardest to compress.
        let mut seed = 1_u32;
        let noisy = image::RgbaImage::from_fn(900, 500, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgba(seed.to_le_bytes())
        });
        noisy.save(&file).unwrap();
        let jpeg = shrink(&file).unwrap();
        assert!(jpeg.len() <= AVATAR_BYTES, "{}", jpeg.len());
        let small = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((small.width(), small.height()), (AVATAR_SIDE, AVATAR_SIDE));
        assert!(round(&jpeg).is_some());
        std::fs::write(&file, "<svg/>").unwrap();
        assert!(shrink(&file).is_none());
        assert!(round(b"nothing").is_none());
    }
}
