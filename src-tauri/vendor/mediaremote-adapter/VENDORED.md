# mediaremote-adapter (vendored)

Source: https://github.com/ungive/mediaremote-adapter
Commit: 9e9dcbe4f05e322a35e818c256b3e960c3a74f28 (2026-11-27)
License: BSD 3-Clause (see LICENSE)

Used on macOS only to read and control Now Playing (Apple restricted the
MediaRemote framework to entitled apps in macOS 15.4; Apple's own
/usr/bin/perl is entitled, and loads this framework).

`build.rs` compiles `src/` into
`resources/mediaremote/MediaRemoteAdapter.framework/MediaRemoteAdapter`
(a plain dylib, ad-hoc signed) and copies `bin/mediaremote-adapter.pl` next
to it. `src/test` is kept for its header; the test client itself is not built.

To update: replace `src/`, `include/`, `bin/` and `LICENSE` from a newer
commit and bump the commit above.
