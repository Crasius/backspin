# Sidecar and settings fixtures

One sidecar per schema version that must still load (rule `testing`, Persistence formats); the
tests are `the_sidecar_fixtures_of_versions_1_to_5_load` and
`a_sidecar_of_version_3_4_and_5_reads_to_the_same_clip` in `src/clip/tests.rs`; version 6 is in `crates/bsp-store/tests/fixtures/`. The overlay's look
values changed without a new version, so the fixtures with the first look are kept as
they were written and the tests hold that they load with the defaults in its place.

- `sidecar_v1.json`: version 1, the same file as `crates/bsp-store/tests/fixtures/sidecar_v1.json`.
- `sidecar_v2.json`: version 2 added the user's tags; this one also holds a facet (added without
  a new version).
- `sidecar_v3.json`: version 3 added the clip's cloud copies: the version-2 clip with a
  verified copy on one target and an unverified one on another.
- `sidecar_v4.json`: version 4 added the input overlay: a mouse part with a look of the
  clip's own, a keyboard part on a preset with two caps of the user's. Its look values are the
  first ones (a press effect, the presets Drift and Shooter): the clip loads with no overlay of
  its own, so it shows the game's or the general style.
- `sidecar_v4_depth.json`: version 4 with today's look values: the pad's plate, a keyboard
  part with a named layout and a look of its own that shows the depth as a fill.
- `sidecar_v4_cloud.json`: the clip of `sidecar_v3.json` as version 4 wrote it, with its `cloud`
  copies.
- `sidecar_v5.json`: version 5 made the copies generic: the same clip with its copies
  under `copies`, as copies of the add-on `cloud-s3` with S3's own fields in `detail`. The three
  read to the same clip.
- `settings_overlay_v1.json`: the overlay section of the settings as the first version wrote it
  (the tests of `src/settings/overlay.rs`): it loads as the default styles.

Written by hand; no generator.
