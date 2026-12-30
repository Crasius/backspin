//! What lies at a place: its list of files ([`files`]), the clips among them ([`clips`]), and the
//! small files beside their videos ([`Files`]).
//!
//! - **A bucket** names a file by its path, so what belongs to a video has its stem.
//! - **A service** names a file by an id of its own and has the path as a label, which is not
//!   unique. A file beside a video names that video in its label (`bsp_cloud::beside`, Labels), and
//!   the newest one holds. Up to version 0.8.0 one that went up with its video did not: it belongs to
//!   the newest video of its name that began before it and was whole by then, for the ids are in the
//!   order the uploads began. Two videos of one name that went up side by side, each with a sidecar
//!   that followed both, cannot be told apart by that, so neither gets a file by its order: an input
//!   track beside another clip's video would be worse than a clip that stays where it is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use backspin_contract::storage::ReadAddress;
use bsp_cloud::beside::{SIDECAR, video_of};
use bsp_cloud::target::{
    ByteRange, ErrorClass, Problem, Recorded, RemoteRef, RemoteStat, TargetError, read_whole,
};
use bsp_cloud::verify::bare_etag;
use bsp_i18n::{Kept, text};
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::super::place::Reach;

/// The largest file that is read (our own): the input track of a day.
const LARGEST: u64 = 256 << 20;
/// The largest file that is read as one of many: what Backspin Cloud signs in one call.
const SMALL: u64 = 1 << 20;

/// A file at the place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct File {
    /// What the place knows it by.
    pub(super) object: String,
    /// `Game/clip.mp4`.
    pub(super) name: String,
    pub(super) bytes: u64,
    pub(super) etag: String,
    pub(super) at: Option<WallTime>,
}

impl File {
    /// What a copy records of it.
    pub(super) fn recorded(&self) -> Recorded {
        let (size, etag) = (ByteSize::from_bytes(self.bytes), bare_etag(&self.etag));
        let stat = RemoteStat { size, etag, ..RemoteStat::default() };
        Recorded { object: self.object.clone(), stat }
    }
}

/// A clip as it lies there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Lying {
    pub(super) video: File,
    /// The files beside the video by their extension; the sidecar is among them.
    pub(super) beside: BTreeMap<String, File>,
}

/// Every file at the place, the newest first where it says when.
pub(super) fn files(reach: &Reach) -> Result<Vec<File>, TargetError> {
    Ok(match reach {
        Reach::Bucket(bucket) => {
            let mut listed = bucket.objects()?;
            listed.sort_by(|a, b| b.modified.cmp(&a.modified));
            let file = |own: bsp_cloud::target::s3::list::Listed| File {
                name: own.object.clone(),
                object: own.object,
                bytes: own.size.as_bytes(),
                etag: own.etag,
                at: None,
            };
            listed.into_iter().map(file).collect()
        }
        // What it recorded of a file here can only be made by reading the whole of it.
        Reach::Folder(_) => {
            return Err(TargetError::new(Problem::Unsupported, text!("storage.folder.no_list")));
        }
        Reach::Signed(service) => {
            let file = |own: backspin_contract::storage::Stored| File {
                object: own.object,
                name: own.name,
                bytes: own.bytes,
                etag: own.etag,
                at: (own.at > 0).then(|| WallTime::from_unix_millis(own.at)),
            };
            service.objects()?.into_iter().map(file).collect()
        }
    })
}

/// The clips among the `files` of a place, the newest first (module doc).
pub(super) fn clips(reach: &Reach, files: Vec<File>) -> Vec<Lying> {
    let mut clips = match reach {
        Reach::Bucket(_) | Reach::Folder(_) => by_path(files),
        Reach::Signed(_) => by_order(files),
    };
    clips.retain(|clip| clip.beside.contains_key(SIDECAR));
    clips
}

/// `Game/clip` and `mp4`.
fn split(name: &str) -> Option<(String, &str)> {
    let extension = Path::new(name).extension()?.to_str()?;
    Some((name.strip_suffix(extension)?.strip_suffix('.')?.to_owned(), extension))
}

/// What belongs to a video has its path (module doc).
fn by_path(files: Vec<File>) -> Vec<Lying> {
    let mut clips = Vec::new();
    let mut at = HashMap::new();
    let mut others = Vec::new();
    for file in files {
        match split(&file.name) {
            Some((stem, "mp4")) => {
                at.insert(stem, clips.len());
                clips.push(Lying { video: file, beside: BTreeMap::new() });
            }
            Some((stem, extension)) => others.push((stem, extension.to_owned(), file)),
            None => {}
        }
    }
    for (stem, extension, file) in others {
        if let Some(clip) = at.get(&stem).and_then(|at| clips.get_mut(*at)) {
            clip.beside.insert(extension, file);
        }
    }
    clips
}

/// The videos of one name whose files name none, in the order they began.
#[derive(Default)]
struct OneName {
    /// Those without a sidecar so far.
    open: Vec<usize>,
    /// Those that were open when the newest of them got its sidecar.
    passed: Vec<usize>,
}

/// What belongs to a video names it, or came after it (module doc).
fn by_order(mut files: Vec<File>) -> Vec<Lying> {
    files.sort_by(|a, b| a.object.cmp(&b.object));
    let mut clips: Vec<Lying> = Vec::new();
    let mut names: HashMap<String, OneName> = HashMap::new();
    let mut unclear: HashSet<usize> = HashSet::new();
    let mut videos: HashMap<String, usize> = HashMap::new();
    let mut told = Vec::new();
    for file in files {
        let Some((name, extension)) = split(&file.name) else { continue };
        if extension == "mp4" {
            videos.insert(file.object.clone(), clips.len());
            names.entry(name).or_default().open.push(clips.len());
            clips.push(Lying { video: file, beside: BTreeMap::new() });
            continue;
        }
        let extension = extension.to_owned();
        if let Some(at) = video_of(&name).and_then(|video| videos.get(video)) {
            told.push((*at, extension, file));
            continue;
        }
        let Some(own) = names.get_mut(&name) else { continue };
        let was_whole = |at: &usize| {
            clips
                .get(*at)
                .is_some_and(|clip| clip.video.at.zip(file.at).is_none_or(|(a, b)| a <= b))
        };
        let Some(at) = own.open.iter().rposition(was_whole) else { continue };
        let is_sidecar = extension == SIDECAR;
        let clip = if is_sidecar { own.open.remove(at) } else { own.open[at] };
        if is_sidecar {
            if own.passed.contains(&clip) {
                // Two videos were open, and two sidecars came: whose is whose nobody can tell.
                unclear.extend(own.passed.iter().copied());
            }
            if !own.open.is_empty() {
                own.passed.clone_from(&own.open);
                own.passed.push(clip);
            }
        }
        if let Some(clip) = clips.get_mut(clip) {
            clip.beside.entry(extension).or_insert(file);
        }
    }
    for at in unclear {
        let Some(clip) = clips.get_mut(at) else { continue };
        tracing::warn!("Which files belong to {} nobody can tell.", clip.video.object);
        clip.beside.clear();
    }
    for (at, extension, file) in told {
        clips.get_mut(at).map(|clip| clip.beside.insert(extension, file));
    }
    clips.reverse();
    clips
}

/// Files that can be read: a service signs the addresses of the small ones in one call.
pub(super) struct Files<'a> {
    reach: &'a Reach,
    addresses: HashMap<String, ReadAddress>,
}

impl<'a> Files<'a> {
    pub(super) fn of<'f>(
        reach: &'a Reach,
        wanted: impl Iterator<Item = &'f File>,
    ) -> Result<Self, Kept> {
        let addresses = if let Reach::Signed(service) = reach {
            let small = wanted.filter(|file| file.bytes <= SMALL);
            let objects: Vec<String> = small.map(|file| file.object.clone()).collect();
            let none = objects.is_empty();
            if none { Ok(HashMap::new()) } else { service.addresses(objects) }
        } else {
            Ok(HashMap::new())
        };
        Ok(Self { reach, addresses: addresses.map_err(|error| error.what)? })
    }

    /// The bytes of `file`; `None` when there is none, or the place cannot give it. Only a line or
    /// a place that does not answer is an error.
    pub(super) fn read(&self, file: Option<&File>) -> Result<Option<Vec<u8>>, Kept> {
        let Some(file) = file.filter(|file| file.bytes > 0) else { return Ok(None) };
        let read = match self.reach {
            Reach::Signed(service) if file.bytes <= SMALL => {
                let Some(address) = self.addresses.get(&file.object) else { return Ok(None) };
                service.fetch(address, file.bytes).map(Some)
            }
            _ if file.bytes <= SMALL => self.small(file),
            _ => read_whole(self.reach.target(), &file.object, LARGEST),
        };
        match read {
            Err(error) if matches!(error.class(), ErrorClass::Later | ErrorClass::Refused) => {
                Err(error.what)
            }
            // Deleted or replaced since the list came: that clip's alone.
            Err(error) => {
                tracing::warn!("{} is not brought back: {error}", file.object);
                Ok(None)
            }
            Ok(read) => Ok(read),
        }
    }

    fn small(&self, file: &File) -> Result<Option<Vec<u8>>, TargetError> {
        let etag = (!file.etag.is_empty()).then(|| file.etag.clone());
        let remote = RemoteRef { etag, ..RemoteRef::named(file.object.clone()) };
        let mut bytes = vec![0; usize::try_from(file.bytes).unwrap_or_default()];
        let range = ByteRange { start: 0, len: file.bytes };
        let read = self.reach.target().read(&remote, range, &mut bytes)?;
        Ok((read == bytes.len()).then_some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(object: &str, name: &str) -> File {
        File { object: object.to_owned(), name: name.to_owned(), ..File::default() }
    }

    fn whole(mut clips: Vec<Lying>) -> Vec<Lying> {
        clips.retain(|clip| clip.beside.contains_key(SIDECAR));
        clips
    }

    /// Of two uploads of one name each has what followed it; a video without a sidecar and a
    /// link's file are no clips.
    #[test]
    fn a_clip_of_a_service_is_a_video_with_the_sidecar_that_followed_it() {
        let clips = whole(by_order(vec![
            file("6", "Game/a.json"),
            file("1", "Game/a.mp4"),
            file("2", "Game/a.jpg"),
            file("3", "Game/a.json"),
            file("4", "Game/a.mp4"),
            file("5", "Game/a.v2.mp4"),
            file("7", "Game/a (link).mp4"),
            file("8", "Game/a.v2.json"),
            file("9", "Other/a.jpg"),
        ]));
        let id = |clip: &Lying, extension: &str| {
            clip.beside.get(extension).map(|stored| stored.object.clone())
        };
        let found: Vec<_> = clips
            .iter()
            .map(|clip| (&*clip.video.object, id(clip, "json").unwrap(), id(clip, "jpg")))
            .collect();
        let s = str::to_owned;
        assert_eq!(found, [("5", s("8"), None), ("4", s("6"), None), ("1", s("3"), Some(s("2")))]);
    }

    /// Two uploads of one name: what was sent later for the first one is its own though the second
    /// one went up in between, the newest one holds, and one for a video that is gone is nobody's.
    #[test]
    fn a_file_sent_later_belongs_to_the_video_it_names() {
        let label =
            |video: &str, extension: &str| bsp_cloud::beside::label("G/a", video, extension);
        let clips = whole(by_order(vec![
            file("01", "G/a.mp4"),
            file("02", "G/a.json"),
            file("03", "G/a.mp4"),
            file("04", "G/a.json"),
            file("05", &label("01", "bspinput")),
            file("06", &label("01", "json")),
            file("07", &label("01", "json")),
            file("08", &label("00", "json")),
        ]));
        let of = |clip: &Lying| -> Vec<String> {
            clip.beside.values().map(|stored| stored.object.clone()).collect()
        };
        assert_eq!(clips.iter().map(of).collect::<Vec<_>>(), [vec!["04"], vec!["05", "07"]]);
    }

    /// Clips that went up side by side under one name: what names its video is that one's in whatever
    /// order it came. What 0.8.0 sent names none, and is nobody's when it cannot be told apart.
    #[test]
    fn files_of_videos_that_went_up_side_by_side_are_never_mixed_up() {
        let label =
            |video: &str, extension: &str| bsp_cloud::beside::label("G/a", video, extension);
        let of = |clips: Vec<Lying>| -> Vec<Vec<String>> {
            let beside =
                |clip: &Lying| clip.beside.values().map(|own| own.object.clone()).collect();
            clips.iter().map(beside).collect()
        };
        let clips = of(by_order(vec![
            file("01", "G/a.mp4"),
            file("02", "G/a.mp4"),
            file("03", &label("02", "bspinput")),
            file("04", &label("01", "bspinput")),
            file("05", &label("01", "json")),
            file("06", &label("02", "json")),
        ]));
        assert_eq!(clips, [["03", "06"], ["04", "05"]]);
        let before = of(by_order(vec![
            file("01", "G/a.mp4"),
            file("02", "G/a.mp4"),
            file("03", "G/a.bspinput"),
            file("04", "G/a.json"),
            file("05", "G/a.json"),
        ]));
        assert_eq!(before, [Vec::<String>::new(), Vec::new()], "whose they are nobody can tell");
        let given_up = of(by_order(vec![
            file("01", "G/a.mp4"),
            file("02", "G/a.mp4"),
            file("03", "G/a.json"),
        ]));
        assert_eq!(given_up, [vec!["03".to_owned()], Vec::new()], "a video that was sent again");
        let at = |object: &str, name: &str, at: i64| File {
            at: Some(WallTime::from_unix_millis(at)),
            ..file(object, name)
        };
        let early = of(by_order(vec![
            at("01", "G/a.mp4", 10),
            at("02", "G/a.mp4", 30),
            at("03", "G/a.json", 20),
        ]));
        assert_eq!(early, [Vec::new(), vec!["03".to_owned()]], "the second was not whole yet");
    }

    /// In a bucket the path decides, in whatever order they are listed.
    #[test]
    fn a_clip_of_a_bucket_is_a_video_with_the_files_of_its_name() {
        let named = ["G/b.json", "G/b.mp4", "G/a.v2.mp4", "G/a.jpg", "G/a.v2.json", "H/a.mp4"];
        let clips = whole(by_path(named.iter().map(|name| file(name, name)).collect()));
        let found: Vec<&str> = clips.iter().map(|clip| &*clip.video.object).collect();
        assert_eq!(found, ["G/b.mp4", "G/a.v2.mp4"]);
    }
}
