//! The page: what the uploads do and where clips go at the left, the rules and the network at the
//! right, once a bucket is set up.

use backspin::prelude::*;
use backspin::storage::{self, Line};
use kit_storage::{
    AfterUploadCard, COLUMN_MIN, HoursCard, NetworkCard, RulesCard, UploadsCard, Words,
};

use crate::S3Storage;
use crate::bucket::Bucket;
use crate::place::WhereClipsGo;

impl S3Storage {
    pub(crate) fn page(&self) -> View {
        let left = column((UploadsCard::new(words()), WhereClipsGo::new(&self.bucket)));
        let is_set_up = self.bucket.read(Bucket::is_set_up);
        let right = is_set_up.then(|| {
            column((
                RulesCard::new(&self.chosen, words()),
                AfterUploadCard::new(&self.chosen, words()),
                NetworkCard::new(&self.chosen, words()),
                HoursCard::new(&self.chosen),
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
        is_copy: false,
        rules_title: t!("rules.what"),
        age_label: t!("rules.age"),
        after_upload_title: t!("rules.after"),
        keep_explained: t!("rules.kept"),
        remove_explained: t!("rules.remove_explained"),
        remove_question: t!("rules.question"),
        remove_confirm: t!("rules.confirm"),
        tested_speed_hint: t!("speed.line", free = Line::FREE),
        typed_speed_hint: t!("speed.typed", free = Line::FREE),
        to_place: t!("speed.to"),
        at_place: t!("speed.at"),
    }
}
