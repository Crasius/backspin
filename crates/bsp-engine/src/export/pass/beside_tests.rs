//! The threads beside a pass, without a card: a line of the test's own stands for it.

use std::sync::{OnceLock, mpsc};

use bsp_media::test_support::{TempDir, write_clip};

use super::*;
use crate::export::Control;
use crate::export::platform::{Event, Line};

/// What the card's thread waits for when its try ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waits {
    /// The next item of a file that does not read.
    Next,
    /// Room in the way of a file that does not take what is written.
    Room,
    /// What the work beside it came to.
    End,
}

/// The pass's waits, one after the other, with a `file` that hangs until it is set.
fn wait<'scope>(
    waits: Waits,
    file: &'scope OnceLock<()>,
    (files, turn): (&'scope Scope<'scope, '_>, &Turn<'_>),
    at_work: &mpsc::Sender<()>,
) -> Result<(), ExportError> {
    let (given, taken) = lane::<u8>(1, turn);
    match waits {
        Waits::Next => {
            let work = move || {
                let _back = file.wait();
                given.put(1);
                Ok(())
            };
            let reading = Beside::start(files, "test", turn, work)?;
            // Nobody hears it in the second try.
            let _pauses = at_work.send(());
            taken.take().map(drop).ok_or_else(|| reading.failure())
        }
        Waits::Room | Waits::End => {
            let work = move || {
                let _back = file.wait();
                while taken.take().is_some() {}
                Ok(())
            };
            let writing = Beside::start(files, "test", turn, work)?;
            assert!(given.put(1), "there is room for one");
            let _pauses = at_work.send(());
            if waits == Waits::Room && !given.put(2) {
                return Err(writing.failure());
            }
            drop(given);
            writing.finish()
        }
    }
}

/// A disk that sleeps or a share that went away must not keep the card from a game or from the next
/// export.
#[test]
fn a_pause_and_a_cancel_free_the_card_while_a_file_still_hangs() {
    let name = &format!("Global\\BackspinExportTest-hangs-{}", std::process::id());
    let all = [Waits::Next, Waits::Room, Waits::End];
    for (waits, cancels) in all.into_iter().flat_map(|waits| [(waits, false), (waits, true)]) {
        let (control, file) = (&Control::new(), &OnceLock::new());
        let (at_work, works) = mpsc::channel();
        let mut tries = 0;
        let done = std::thread::scope(|scope| {
            scope.spawn(move || {
                works.recv().unwrap();
                if cancels {
                    control.cancel();
                } else {
                    control.pause();
                }
                // The file hangs all the while: this waits for the card alone.
                let line = Line::take(name, &Event::new().unwrap()).unwrap();
                assert!(line.is_some());
                drop(line);
                file.set(()).unwrap();
                control.resume();
            });
            control.on_the_card(&mut None::<()>, |files, turn, _| {
                tries += 1;
                let _card = turn.wait(|ended| Line::take(name, ended))?;
                wait(waits, file, (files, turn), &at_work)
            })
        });
        if cancels {
            assert!(matches!(done, Err(ExportError::Cancelled)), "{done:?}");
        } else {
            assert_eq!((done.is_ok(), tries), (true, 2), "{done:?}: again after the pause");
        }
    }
}

#[test]
fn items_come_in_their_order_and_their_buffers_go_back() {
    let control = Control::new();
    let made = control.on_the_card(&mut None::<()>, |files, turn, _| {
        let (given, taken) = lane::<Vec<u8>>(2, turn);
        let work = move || {
            let mut own = 0;
            for number in 0..100_u8 {
                let mut item = given.spare().unwrap_or_else(|| {
                    own += 1;
                    Vec::new()
                });
                item.clear();
                item.push(number);
                assert!(given.put(item));
            }
            Ok(own)
        };
        let numbers = Beside::start(files, "test", turn, work)?;
        let mut got = Vec::new();
        while let Some(item) = taken.take() {
            got.extend_from_slice(&item);
            taken.give_back(item);
        }
        Ok((got, numbers.finish()?))
    });
    let (got, own) = made.unwrap();
    assert_eq!(got, (0..100).collect::<Vec<u8>>());
    assert!(own <= 4, "{own} buffers: two on their way, one in each hand");
}

/// The pass hears what happened to the file, not that a thread ended.
#[test]
fn a_file_that_fails_is_the_failure_of_the_pass() {
    let dir = TempDir::new("export-beside");
    let control = Control::new();
    let nowhere = dir.join("not there").join("clip.mp4");
    let failed = control.on_the_card(&mut None::<()>, |files, turn, _| {
        let packets = Packets::into_spool((nowhere.clone(), VideoCodec::H264, 100), files, turn)?;
        (0..100).try_for_each(|_| packets.push(&[0, 0, 0, 1, 0x65], true))
    });
    let Err(ExportError::Write(error)) = failed else { panic!("{failed:?}") };
    assert_eq!(error.kind(), io::ErrorKind::NotFound);

    // A clip that is shorter than its index says: cut off behind it.
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let clip = Clip::open(&path, None).unwrap();
    let last = clip.track.samples[clip.last].offset;
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(last).unwrap();
    let mut read = 0;
    let failed = control.on_the_card(&mut None::<()>, |files, turn, _| {
        let samples = Samples::of(&clip, files, turn)?;
        loop {
            let sample = samples.next()?;
            read += 1;
            samples.give_back(sample);
        }
        #[expect(unreachable_code, reason = "the loop ends with the sample that does not read")]
        Ok(())
    });
    assert!(matches!(failed, Err(ExportError::Media(_))), "{failed:?}");
    assert_eq!(read, clip.last - clip.key, "every sample before it");
}
