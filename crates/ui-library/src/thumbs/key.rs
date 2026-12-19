//! What names a thumbnail (US-09): the clip's id plus its video's size and modified time, the
//! moment the picture shows (`bsp_store::library::picture::moment`), where the video is and the
//! width bucket it is decoded at. A rename or a favourite changes none of them, so nothing reloads;
//! a re-encoded or still-growing video changes its size or time and a cut one its size, so a stale
//! picture is never served. A trim an older version kept in the sidecar changes none of them.
//!
//! Where the video is counts because a Bring back changes nothing else: a clip only on a copy
//! carries the copy's size and time, and the download restores both, so its card kept the poster it
//! showed while the clip was away until the app restarted. The disk cache's name leaves it out: the
//! picture is the same file wherever the video is.

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::picture::{self, Moment, PICTURE_WIDTH, Stamp};

/// The widths textures are decoded at from the stored picture, in physical pixels. A card takes
/// the smallest that covers it, so a window resize within a bucket decodes nothing; our own
/// numbers, from 240 pt cards at 1x up to the stored picture's own width (its module doc, Size).
pub const WIDTH_BUCKETS: [u32; 4] = [320, 480, 640, PICTURE_WIDTH];
/// The blurred stand-in's decode (a tile shows its stored picture blurred until the sharp one is
/// in): at an eighth of the stored width, which a JPEG decoder scales for free, then shrunk to the
/// stand-in (`super::stand_in`).
pub const TINY_WIDTH: u32 = PICTURE_WIDTH / 8;

/// The key of one decoded picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub id: ClipId,
    pub video_bytes: u64,
    pub modified_ms: i64,
    pub moment: Moment,
    /// The video is on this PC, not only on a copy (module doc).
    pub here: bool,
    pub width: u32,
}

impl ThumbKey {
    /// The picture of `entry`, whose video is on this PC when `here`, for a card `pixels_wide`
    /// physical pixels wide.
    pub fn of(entry: &ClipEntry, here: bool, pixels_wide: f32) -> Self {
        Self {
            id: entry.id,
            video_bytes: entry.size.as_bytes(),
            modified_ms: entry.modified.as_unix_millis(),
            moment: picture::moment(&entry.sidecar),
            here,
            width: bucket(pixels_wide),
        }
    }

    /// The key of the blurred stand-in of `entry`.
    pub fn tiny(entry: &ClipEntry, here: bool) -> Self {
        Self::of(entry, here, 1.0).stand_in()
    }

    /// The key of this picture's blurred stand-in.
    #[must_use]
    pub fn stand_in(&self) -> Self {
        Self { width: TINY_WIDTH, ..self.clone() }
    }

    /// Whether this is the blurred stand-in's key.
    pub fn is_tiny(&self) -> bool {
        self.width == TINY_WIDTH
    }

    /// Whether the picture of this key serves `wanted`: the same picture of the clip, sharp, at
    /// least as wide. One clip drawn at two widths in a frame (its tile and the details panel's
    /// picture, a hero at 2x) then holds the wider one instead of trading the two every frame.
    pub fn covers(&self, wanted: &Self) -> bool {
        !self.is_tiny()
            && self.width >= wanted.width
            && Self { width: wanted.width, ..self.clone() } == *wanted
    }

    /// The stamp the clip's stored picture must carry.
    pub fn stamp(&self) -> Stamp {
        Stamp { moment: self.moment, video_bytes: self.video_bytes }
    }

    /// The texture's name.
    pub fn texture_name(&self) -> String {
        format!("{}-{}", self.stem(), self.width)
    }

    /// The whole picture's name in the disk cache, for every width: only the characters
    /// `DiskCache` keys allow, far below its 120.
    pub fn cache_name(&self) -> String {
        format!("{}.jpg", self.stem())
    }

    fn stem(&self) -> String {
        let Moment { at, earliest } = self.moment;
        format!("{}-{}-{}-{}", self.id, self.video_bytes, at.as_millis(), earliest.as_millis())
    }
}

/// The smallest bucket at least `pixels_wide` wide, else the largest.
pub fn bucket(pixels_wide: f32) -> u32 {
    WIDTH_BUCKETS
        .iter()
        .copied()
        .find(|&width| f64::from(width) >= f64::from(pixels_wide))
        .unwrap_or(PICTURE_WIDTH)
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{ClipKind, Trim};
    use bsp_model::time::{TimeSpan, WallTime};
    use bsp_model::units::ByteSize;

    use super::{ThumbKey, bucket};
    use crate::logic::tests::{clip, kill};

    #[test]
    fn keys_name_the_content_not_the_title_or_the_favourite() {
        let entry = clip(7, "cs2", ClipKind::Auto, &[kill(true)]);
        let key = ThumbKey::of(&entry, true, 400.0);
        let mut renamed = entry.clone();
        renamed.sidecar.title = Some("Ancient overtime".to_owned());
        renamed.sidecar.favourite = true;
        renamed.video_path = renamed.video_path.with_file_name("Ancient overtime.mp4");
        assert_eq!(
            ThumbKey::of(&renamed, true, 400.0),
            key,
            "a rename or a favourite reloads nothing"
        );
        let mut grown = entry.clone();
        grown.size = ByteSize::from_mib(21);
        assert_ne!(
            ThumbKey::of(&grown, true, 400.0),
            key,
            "a changed video never serves the old picture"
        );
        let mut touched = entry.clone();
        touched.modified = WallTime::from_unix_millis(entry.modified.as_unix_millis() + 1);
        assert_ne!(ThumbKey::of(&touched, true, 400.0), key);
        let mut legacy = entry.clone();
        legacy.sidecar.trim =
            Some(Trim { start: TimeSpan::from_secs(29), end: TimeSpan::from_secs(40) });
        assert_eq!(
            ThumbKey::of(&legacy, true, 400.0),
            key,
            "a sidecar's old trim is no other picture"
        );
        assert_ne!(ThumbKey::of(&entry, true, 700.0), key, "another bucket is another texture");
        assert_eq!(
            ThumbKey::of(&entry, true, 700.0).cache_name(),
            key.cache_name(),
            "the same file"
        );
        assert!(key.texture_name().ends_with("-480"), "{}", key.texture_name());
        let away = ThumbKey::of(&entry, false, 400.0);
        assert_ne!(away, key, "a Bring back asks for the picture again");
        assert!(!away.covers(&key) && !key.covers(&away), "and no poster serves the clip here");
        assert_eq!(away.cache_name(), key.cache_name(), "the same picture wherever the video is");
        let name = key.cache_name();
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        assert!(name.len() <= 120 && name.chars().all(allowed), "{name}");
    }

    #[test]
    fn a_wider_sharp_picture_serves_a_narrower_tile_and_no_stand_in_does() {
        // The tile at 480 and the details panel's picture at 640 of one clip in one frame: the
        // 640 serves both, so the store never trades them back and forth (a page that never
        // settled before).
        let entry = clip(7, "cs2", ClipKind::Auto, &[kill(true)]);
        let (tile, panel) = (ThumbKey::of(&entry, true, 460.0), ThumbKey::of(&entry, true, 640.0));
        assert!(panel.covers(&tile) && !tile.covers(&panel));
        assert!(tile.covers(&tile));
        assert!(
            !ThumbKey::tiny(&entry, true).covers(&ThumbKey::of(&entry, true, 10.0)),
            "never the blur"
        );
        let mut grown = entry;
        grown.size = ByteSize::from_mib(21);
        assert!(!panel.covers(&ThumbKey::of(&grown, true, 460.0)), "nor another picture");
    }

    #[test]
    fn buckets_cover_the_card_and_stop_at_the_stored_width() {
        assert_eq!(bucket(1.0), 320);
        assert_eq!(bucket(320.0), 320);
        assert_eq!(bucket(320.5), 480);
        assert_eq!(bucket(815.0), 816);
        assert_eq!(bucket(4000.0), 816);
    }
}
