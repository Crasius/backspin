//! Where clips go (`super`, module doc): the provider, the bucket's place, the keys, and "Save
//! and test" with the outcome under it.
//!
//! The endpoint is what the user copies from the provider's console; the region of Amazon S3,
//! Backblaze B2 and Cloudflare R2 follows from it (`super::preset`), and only `MinIO` and other
//! S3-compatible stores show an optional Region row.
//!
//! The form keeps what the user types until the settings change under it ([`Model`]'s
//! revision); the key fields start empty every time and say whether keys are stored. A save
//! sends the keys only when both halves were typed.

use bsp_cloud::TargetId;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{CloudTarget, S3Provider, S3Target, TargetKind};
use bsp_cloud::target::s3::endpoint::with_scheme;
use egui::Ui;
use ui_theme::theme::icons;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::field::{row_secret_field, row_text_field};
use ui_widgets::layout::panel::{card, group_title, message};

use super::preset::{self, PROVIDERS, Place};
use super::{Ask, Model, Test, words};

/// The id a target first saved on this page gets (our own).
const FIRST_TARGET: &str = "main";

/// What the user types (module doc).
#[derive(Default)]
pub(crate) struct Form {
    revision: Option<u64>,
    pub(super) place: Place,
    pub(super) bucket: String,
    pub(super) prefix: String,
    pub(super) access_key: String,
    pub(super) secret_key: String,
}

fn s3_of(target: &CloudTarget) -> &S3Target {
    match &target.kind {
        TargetKind::S3(s3) => s3,
    }
}

impl Form {
    /// Reads the model's target when the settings changed since the last read.
    pub(super) fn follow(&mut self, model: &Model) {
        if self.revision == Some(model.revision) {
            return;
        }
        let s3 = model.target().map(s3_of).cloned();
        let configured = s3.is_some();
        let s3 = s3.unwrap_or_default();
        *self = Self {
            revision: Some(model.revision),
            place: Place {
                provider: configured.then_some(s3.provider),
                endpoint: s3.endpoint,
                region: s3.region,
            },
            bucket: s3.bucket,
            prefix: s3.prefix,
            access_key: String::new(),
            secret_key: String::new(),
        };
    }

    /// The target as the form has it, in place of the model's first.
    fn target(&self, model: &Model) -> CloudTarget {
        let first = model.target();
        let provider = self.place.provider.unwrap_or(S3Provider::Other);
        CloudTarget {
            id: first.map_or_else(first_id, |target| target.id.clone()),
            // The add-on names an unnamed target after its provider (`CloudTarget::normalize`).
            name: String::new(),
            kind: TargetKind::S3(S3Target {
                provider,
                endpoint: with_scheme(&self.place.endpoint),
                // `missing` holds the save back while the endpoint names no region.
                region: self.place.region().unwrap_or_default(),
                bucket: self.bucket.clone(),
                prefix: self.prefix.clone(),
                addressing: preset::preset(provider).addressing,
            }),
            after_upload: first.map(|target| target.after_upload).unwrap_or_default(),
            // The test that follows the save writes it again.
            last_check: None,
        }
    }

    /// Why the form cannot be saved yet, in words; `None` when it can.
    fn missing(&self, model: &Model) -> Option<&'static str> {
        let typed_keys = !self.access_key.is_empty() && !self.secret_key.is_empty();
        if self.place.provider.is_none() {
            Some("Pick a provider.")
        } else if self.place.endpoint.trim().is_empty() {
            Some("Fill in the endpoint.")
        } else if let Err(why) = self.place.region() {
            Some(why)
        } else if self.bucket.trim().is_empty() {
            Some("Fill in the bucket.")
        } else if !model.keys_stored && !typed_keys {
            Some("Fill in both keys.")
        } else {
            None
        }
    }

    /// Draws the group (module doc).
    pub(super) fn show(&mut self, ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
        group_title(ui, "Where clips go");
        let stored = if model.keys_stored { "Stored. Type both to replace them." } else { "" };
        let hints = preset::preset(self.place.provider.unwrap_or(S3Provider::Other));
        card(ui, None, |ui, rows| {
            rows.setting(ui, ("Provider", None), |ui| {
                // Before a pick the list leads with what to do (module doc).
                let lead = usize::from(self.place.provider.is_none());
                let mut labels: Vec<&str> = Vec::with_capacity(PROVIDERS.len() + 1);
                if lead == 1 {
                    labels.push("Choose a provider");
                }
                labels.extend(PROVIDERS.iter().map(|provider| preset::label(*provider)));
                let at = self.place.provider.and_then(|p| PROVIDERS.iter().position(|o| *o == p));
                let mut picked = at.map_or(0, |at| at + lead);
                if dropdown::choose(ui, Look::PANEL, &labels, &mut picked, "Provider")
                    && let Some(provider) = picked.checked_sub(lead).and_then(|i| PROVIDERS.get(i))
                {
                    self.place.provider = Some(*provider);
                }
            });
            if self.place.provider.is_none() {
                return;
            }
            rows.setting(ui, ("Endpoint", hints.endpoint_note), |ui| {
                row_text_field(ui, &mut self.place.endpoint, (hints.endpoint_hint, "Endpoint"))
            });
            if self.place.asks_region() {
                rows.setting(ui, ("Region", Some("Optional. Empty is us-east-1.")), |ui| {
                    row_text_field(ui, &mut self.place.region, ("us-east-1", "Region"))
                });
            }
            rows.setting(ui, ("Bucket", None), |ui| {
                row_text_field(ui, &mut self.bucket, ("backspin", "Bucket"))
            });
            rows.setting(ui, ("Folder in the bucket", Some("Empty is the bucket's top.")), |ui| {
                row_text_field(ui, &mut self.prefix, ("Optional", "Folder in the bucket"))
            });
            let hint = (!stored.is_empty()).then_some(stored);
            rows.setting(ui, ("Access key id", hint), |ui| {
                row_text_field(ui, &mut self.access_key, ("", "Access key id"))
            });
            rows.setting(ui, ("Secret key", Some("Kept in Windows' Credential Manager.")), |ui| {
                row_secret_field(ui, &mut self.secret_key, ("", "Secret key"))
            });
            let missing = self.missing(model);
            let testing = model.test == Some(Test::Testing);
            rows.setting(ui, ("Connection", missing), |ui| {
                let enabled = missing.is_none() && !testing;
                let saved = model.target().is_some_and(|target| *target == self.saved_as(model));
                let typed = !self.access_key.is_empty();
                let (label, icon) = if saved && !typed {
                    ("Test again", icons::ARROW_CLOCKWISE)
                } else {
                    ("Save and test", icons::LINK_SIMPLE)
                };
                let button = Button::primary(label).with_icon(icon).busy(testing);
                if ui.add_enabled_ui(enabled, |ui| button.show(ui)).inner.clicked() {
                    if saved && !typed {
                        asks.push(Ask::Test);
                    } else {
                        asks.push(self.save(model));
                    }
                }
            });
            if let Some((line, tone)) = words::test(model) {
                message(ui, &line, tone, None);
            } else if model.target().is_none() {
                message(
                    ui,
                    "Nothing uploads until the connection test passed.",
                    Tone::Neutral,
                    None,
                );
            }
        });
    }

    /// The model's target with the form's fields and the saved state's check, to tell whether
    /// the form holds what is saved.
    fn saved_as(&self, model: &Model) -> CloudTarget {
        let mut target = self.target(model);
        if let Some(first) = model.target() {
            target.name.clone_from(&first.name);
            target.last_check = first.last_check;
            let (TargetKind::S3(form), TargetKind::S3(saved)) = (&mut target.kind, &first.kind);
            form.addressing = saved.addressing;
        }
        target
    }

    /// The save of the form; the typed keys leave the form with it.
    fn save(&mut self, model: &Model) -> Ask {
        let keys =
            S3Keys::new(std::mem::take(&mut self.access_key), std::mem::take(&mut self.secret_key));
        Ask::Save { target: Box::new(self.target(model)), keys }
    }
}

/// The id of the first target saved here.
fn first_id() -> TargetId {
    TargetId::new(FIRST_TARGET).expect("FIRST_TARGET is spelt as a target id")
}
