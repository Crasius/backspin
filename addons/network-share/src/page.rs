//! The page: what the copies do and where clips go at the left, the rules at the right, once a
//! folder is set up.

use backspin::prelude::*;
use backspin::storage;
use kit_storage::{AfterUploadCard, COLUMN_MIN, RulesCard, UploadsCard, Words};

use crate::place::WhereClipsGo;
use crate::{NetworkShare, Share};

impl NetworkShare {
    pub(crate) fn page(&self) -> View {
        let left = column((UploadsCard::new(words()), WhereClipsGo::new(&self.share)));
        let is_set_up = self.share.read(Share::is_set_up);
        let right = is_set_up.then(|| {
            column((
                RulesCard::new(&self.chosen, words()),
                AfterUploadCard::new(&self.chosen, words()),
            ))
        });
        columns(COLUMN_MIN, left, right).on_arrive(storage::show)
    }
}

fn words() -> Words {
    Words {
        uploads_title: t!("uploads.title"),
        uploads_switch: t!("uploads.switch"),
        stored_clips: t!("uploads.stored"),
        no_place_yet: t!("uploads.no_place"),
        is_copy: true,
        rules_title: t!("rules.what"),
        age_label: t!("rules.age"),
        after_upload_title: t!("rules.after"),
        keep_explained: t!("rules.kept"),
        remove_explained: t!("rules.remove_explained"),
        remove_question: t!("rules.question"),
        remove_confirm: t!("rules.confirm"),
        ..Words::default()
    }
}
