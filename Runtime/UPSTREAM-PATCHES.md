# Windows UI runtime

This directory contains three third-party source distributions. Their own
licenses, notices and copyright statements apply, including to the patches
distributed with those crates. They are outside the scope of the root license.

| Directory | Upstream | License |
| --- | --- | --- |
| gpui-pre | [GPUI 0.3.14](https://crates.io/crates/gpui-pre/0.3.14) | [Apache-2.0](gpui-pre/LICENSE-APACHE) |
| gpui-pre-windows | [GPUI Windows 0.3.14](https://crates.io/crates/gpui-pre-windows/0.3.14) | [Apache-2.0](gpui-pre-windows/LICENSE-APACHE) |
| accesskit_windows | [AccessKit 0.34.0](https://crates.io/crates/accesskit_windows/0.34.0) | [MIT](accesskit_windows/LICENSE-MIT) or [Apache-2.0](accesskit_windows/LICENSE-APACHE) |

The Windows port uses the patched distributions originally preserved in
[the v1.0.0 third-party directory](https://github.com/ximu5004-source/MAC-Desktop-Community/tree/f423374/Arke/third_party).
That directory documents the patches and their licenses in its
[upstream record](https://github.com/ximu5004-source/MAC-Desktop-Community/blob/f423374/Arke/third_party/README.md).
The GPUI components retain the changes to window composition, input dispatch
and rendering invalidation. The AccessKit project supplies the two license
files included here. All application views live outside this directory.


The Windows renderer has an opt-in final alpha clip for transparent client
windows. It uses the existing rounded quad shader on four small corner tiles,
preserving rectangular hit testing for edge resizing. Switching to a maximized
or fullscreen window removes the clip.
