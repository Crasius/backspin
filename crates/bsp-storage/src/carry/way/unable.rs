//! Why a clip did not get where it goes ([`Unable`]), sorted by who can end it: the clip alone, time, the
//! user, or a stop (`crate::carry::crew`, What fails).

use std::io;
use std::path::Path;

use bsp_cloud::target::{ErrorClass, Problem};
use bsp_cloud::transfer::TransferError;
use bsp_i18n::{Kept, kept};
use bsp_store::library::clip_move::folder::CopyError;

/// Why a clip did not get there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::carry) enum Unable {
    /// This clip does not go; the others may.
    Clip(Kept),
    /// Nothing failed: the clip stays, for deleting its copy would lose something only the user can
    /// decide about.
    Stays(Kept),
    /// Nothing is wrong with it: a place is busy, somebody watches it.
    Later(Kept),
    /// The same, and nobody has to do anything about it: a place is not reached.
    Away(Kept),
    /// It may go another time: its file changed meanwhile or is another program's just now, or its
    /// bytes came damaged.
    Again(Kept),
    /// No clip goes before the user did something.
    Move(Kept),
    Stopped,
}

impl From<TransferError> for Unable {
    fn from(error: TransferError) -> Self {
        let words = error.words();
        match error {
            TransferError::Target(error) | TransferError::Source(error) => match error.class() {
                _ if error.is(Problem::Stopped) => Self::Stopped,
                _ if error.is(Problem::Damaged) => Self::Again(words),
                _ if error.is(Problem::Unreachable) => Self::Away(words),
                ErrorClass::Later => Self::Later(words),
                ErrorClass::Refused => Self::Move(words),
                ErrorClass::Clip | ErrorClass::Unsupported => Self::Clip(words),
            },
            TransferError::File { .. } | TransferError::OtherVideo(_) => Self::Clip(words),
            // What was read is another file by now, or arrived as something else.
            TransferError::FileChanged | TransferError::WrongCopy(_) => Self::Again(words),
            TransferError::Stopped => Self::Stopped,
        }
    }
}

pub(super) fn is_full(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

pub(super) fn unsaved(error: &io::Error) -> Unable {
    Unable::Clip(kept!("carry.unsaved", error = error.to_string()))
}

/// The clip's file was not written: another program may be at it just now.
pub(super) fn unmarked(error: &io::Error) -> Unable {
    Unable::Again(kept!("carry.unmarked", error = error.to_string()))
}

/// Why the work in `folder` did not go on.
pub(super) fn unable(folder: &Path, why: CopyError) -> Unable {
    let name = folder.display().to_string();
    match why {
        CopyError::Away(error) => {
            tracing::info!("The folder of the move cannot be reached: {error}");
            Unable::Move(kept!("carry.folder_away", folder = name))
        }
        CopyError::Full => Unable::Move(kept!("carry.folder_full", folder = name)),
        CopyError::Stopped => Unable::Stopped,
        CopyError::Failed(error) => {
            Unable::Clip(kept!("carry.not_copied", folder = name, error = error.to_string()))
        }
    }
}
