# Changelog

What changed for players in each release of Backspin. The newest release is on top; `ci/release-notes.sh` publishes a release's section as its notes.

## v0.9.0

- **A first start that explains itself.** Backspin shows how a clip is made, tests what your graphics card can record and suggests settings for your PC. You pick your hotkeys, sound and clips folder on the way, or skip it all. If you already use Backspin, everything stays as it is.
- **Everybody can get Backspin Cloud.** You no longer need an invitation: sign in with your email and pick a plan.
- **New quality levels: Small files, Balanced and High.** New clips take far less space than before. "Near lossless" is gone: if you used it, your recording settings go back to the defaults, so have a look at them. For more, set your own bitrate.
- **New installs record at 60 FPS.** Your own setting stays.
- **Drag the side panels to the width you want,** in the library, beside the player and in the settings. A double-click brings the usual width back.
- **Your storages connect even with a dead network cable beside working Wi-Fi.** Backspin Cloud and your own storage could look offline then.

## v0.8.2

- **Long dialogs use the whole window.** They scroll only when the window is full.
- **Stopping an upload works right away,** also when it goes on with one from earlier. A game that starts holds such an upload at once too.
- **A download keeps what it already has** when another program, such as a virus scanner, uses its file for a moment. The next try goes on from there.
- **Your own S3 storage can encrypt with a KMS key.** Backspin refused such a bucket before. Now you can set it up, and your clips move into it and out of it.
- **Backspin tells you when it hangs.** Open it a second time while the first one does not answer, and it says what you can do.
- **The setup says in plain words what went wrong** and what to do next.

## v0.8.1

- **One download with everything.** The setup and the portable version bring Backspin Cloud too, so the downloads called "WithCloud" are gone. In the setup you pick it or leave it out, like every other add-on, and it stays off until you sign in. If you used "WithCloud" before, just take the normal download from now on.

## v0.8.0

- **Playing a clip takes far less of your PC.** A clip in 1440p at 144 fps needs about a fifth of the processor time it needed in 0.7.3, and a quarter of the memory.
- **Exports and re-encodes are about twice as fast.** On a PC with an RTX 5090, 24 seconds in 1440p for YouTube are ready in 6 seconds, and with your keys and mouse in the picture in 9. In 0.7.3 it took 11 and 22. With several clips in a row, the next one starts right away.
- **A big library feels like a small one.** With 20,000 clips the wall scrolls as smoothly as with 100, and Backspin comes to rest much sooner after its start.
- **Big clips use your whole line** when they upload or download. Your speed limit in the settings still counts.
- **Moving clips to another storage takes a fraction of the time.** Many clips go at once and use your whole line, straight from one storage to the other without filling your drive. The page shows the clips on their way, how fast it goes and how long it still takes, and the move goes on when you close Backspin. "Move clips…" is on the page of every storage now, and it also takes your clips to this PC or into a folder.
- **Your clips come back on a new PC.** Sign in to Backspin Cloud, and the clips it keeps are in your library again. For your own S3 storage, click "Add to library" on its page.
- **Your storage keeps all of a clip.** Its title, tags, picture, mouse movements and key presses go along, also when you change them later. "Remove input data" removes them there too.
- **See how far your uploads are.** The page of every storage shows how many clips wait, how far the uploads are and how long they still take.
- **Backspin Cloud uploads by your rules.** Several clips go at once. You set a speed limit, the upload hours and whether it uploads on a metered connection, and "Test speed" measures your line.
- **Delete clips together with their copies.** The question before a delete names each storage that has a copy, and you choose there whether the copies go too. This works for one clip and for many.
- **An upload no longer replaces another clip.** On your own S3 storage every new clip gets a short code in its file name, for example `Ace (x3f9a0c41d27be865).mp4`. Backspin itself does not show it. On a network share a taken name gets a number: `Ace (2).mp4`.
- **Recording takes less from your game.** This helps most in AV1 at 1440p when the game already keeps your graphics card busy.
- **Backspin in Spanish.** The whole app, the setup and the add-ons speak Spanish too. Pick it in Settings, General. The translation comes from the community, and Settings, About names who made it.
- **Backspin tests the codecs of your graphics card.** When one of them fails with your driver, Backspin records in the next one that works and tells you. "Test codecs" in the Codec list tests them again, for example after a driver update.
- **Lay your own pictures over your clips,** such as a logo. Add a PNG or JPEG in the Overlay section beside a clip, drag it where you want it, and choose its size, its corners and when it shows. It stands in one list with the mouse and the keys, and "Save with overlay" puts it into the new video. Set it once for a game or for all games, in the clip with "Use for…" or in the settings. An upload does not take your pictures along yet.
- **Counter-Strike 2 clips your clutches.** You are the last one alive in your team and win the round with a kill or a defuse: that round becomes a clip, from the moment you were alone to its end, called for example "Clutch 1v3". Like multi-kills, it is on as soon as you have installed the game's events in Settings, Games.
- **Every game, input overlay and storage is an add-on now.** Settings, Add-ons shows them by group, games with their picture, and you can switch off what you do not need. Your settings, keys, sign-ins and clips stay as they are.
- **Choose your add-ons when you install Backspin.** The setup shows them by group, all of them switched on. An update keeps your choice. Later, "Add or remove" in Settings, Add-ons opens the setup again.
- **Install add-ons other people made.** Settings, Add-ons takes one from its file. Before it does, Backspin shows you who made it and what it may do.
- **More clips from other programs play in Backspin,** and they keep their colours when you export or re-encode them.
- **A game window you resize keeps its proportions in the recording.** The free space beside it is black, and after a change of the resolution the full picture is back within a few frames.
- **A long fight keeps all its kills.** When it becomes several clips, the next one starts a few seconds before the last one ends. The kills in those seconds are now marked and counted in both.
- **Kills in quick succession each keep their sign on the timeline.** They share one plate. When more than five moments share it, it shows each sign once with its number.
- **Moving a clip between two storages keeps both versions of it.** When one storage has your cut and the other one still has the whole clip, both stay and Backspin tells you.
- What you type in another window stays out of the key overlay, also when your PC stutters at that moment.
- When Backspin or your PC stops in the middle of an export, no half-finished video stays in your clips folder.
- When Backspin or your PC stops just after a clip was written, the clip is in your library after the next start.
- A clip whose name starts with a dot no longer disappears from your library.
- A clip you brought back to this PC stays on it.
- Backspin closes right away, also when a storage does not answer.
- When you cut a clip that an older version uploaded, the storage keeps the uncut one too. It goes when you delete the clip there.
- Do several PCs keep their clips in the same storage? Update Backspin on all of them. On a network share 0.7.3 can still delete or replace the wrong clip, and in your own S3 storage one that was uploaded before the update. It also cannot bring back clips that 0.8.0 put on a network share.

## v0.7.3

- **Backspin in German.** The whole app, the setup and the add-ons now speak English and German. Backspin follows the language of Windows. You can pick the other one in Settings, General, and it changes at once.
- **Share a clip by a link.** With a Backspin Cloud plan that includes it, right-click a clip and click "Share link". Backspin uploads the clip and copies the link, and anyone who has it can watch the clip in a browser. One click uses the default quality from the settings of Backspin Cloud. The menu beside it has the others: **Original quality** for the picture as you recorded it, or a smaller copy with the quality levels you know from Re-encode: **High**, **Balanced** or **Small**. It shows the size of each. Balanced and Small play on every phone and PC. "Copy link" and "Stop sharing" are in the same menu, right under Play. The clip's tile shows each step while the link is made, and a link mark for as long as the clip is shared. A clip recorded in 4:4:4 is converted for its link, because browsers do not play 4:4:4.
- **Add-ons on one page.** Settings, Add-ons is now a compact list. Click an add-on to see exactly what it may do and which servers it connects to, and to uninstall it without the setup.
- The add-on for your own S3 storage is now called **Private Cloud**. Your settings and clips stay as they are.
- The HDR switch in the recording settings is gone, because it had no effect. Backspin saves every clip in standard colour (SDR), also from a game in HDR.
- The list of graphics cards no longer shows your card several times when a virtual display is installed, for example from Parsec or Apollo.

## v0.7.2

- Backspin Cloud can now keep clips at more than one storage provider in the EU. If you use Backspin Cloud, install this version: a later change of the provider then needs nothing from you.
- Your chosen graphics card stays chosen after a Windows restart.

## v0.7.1

- **Move clips from one storage place to another**, in any direction: your own S3 storage, your NAS or Backspin Cloud. You find it in Settings, Storage once two places are on. The first copies stay unless you choose to delete them, and then each one goes only after the new place confirmed its own copy. The move runs while Backspin is open and no game runs.
- **Backspin Cloud is in a closed test.** It is an optional add-on that keeps old clips online for players without storage of their own. You need an invitation or a gift for it. You cannot buy a plan yet.
- **Two variants to download.** The setup and the portable version come without Backspin Cloud and, as "WithCloud", with it. Everything else is the same in both. If you use Backspin Cloud, update with the "WithCloud" download.
- Fixed: a clip that you sent to your NAS by hand while a game ran was copied again and again.
- Settings, Storage now shows every place your clips go to and lets you switch each one on or off.
- The program of the S3 add-on is now called "Backspin S3 Storage.exe". Your settings and uploaded clips stay as they are.

## v0.6.3

- On AMD Radeon RX 9000 cards, recordings and the replay buffer keep their video when you record at a bitrate.
- Record in AV1 on AMD Radeon RX 9000 cards.
- The file size per hour in the quality settings now fits on one short line.

## v0.6.2

- Open a clip over your library. Tags, collections, moments and audio controls share one scrollable panel. File size and duration stay visible.
- Search for tags and collections or create them without leaving the clip.
- Drag either end of the filmstrip to trim a clip. The save actions appear as soon as you adjust the cut.
- Played frames turn blue up to a white line. Event icons stay visible as the line passes them, including in full screen.
- Choose **Split into clips** on a long recording to apply your game's auto clip rules. Backspin keeps the original recording.
