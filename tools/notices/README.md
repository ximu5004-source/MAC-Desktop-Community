# Supplemental dependency texts

The package creates `THIRD-PARTY-NOTICES.txt` with `tools/Write-Notices.ps1`. It reads the exact Cargo packages used for the Windows target and keeps every packaged license and attribution file. Identical texts are stored once in the resulting document. Some crates omit the repository-level license when published.

- [Dropbox alloc-stdlib 0.2.4](https://github.com/dropbox/rust-alloc-no-stdlib/blob/ae42d22078b98549e987d2f03d12df7b984fde47/LICENSE) and [Taffy 0.15.1](https://github.com/DioxusLabs/taffy/blob/0064bd54cbe38bf1d8bcd6ec6ab0704d45fb048a/LICENSE) include their original notices here.
- [AccessKit](https://github.com/AccessKit/accesskit/blob/a55d3e1a18bb9ef0e4bccc9083fb13c3e0ad8969/LICENSE.chromium) also credits Chromium. The standard Apache and MIT texts are in [the runtime](../../Runtime/accesskit_windows/).
- The Windows dependency list includes [seahash](https://docs.rs/crate/seahash/4.1.0/source/Cargo.toml) and [simd_helpers](https://github.com/lu-zero/simd_helpers/blob/ca1a2f84aa386d758e98f8a609d990263932fb85/Cargo.toml). For these MIT packages the generator pairs the [SPDX MIT text](https://github.com/spdx/license-list-data/blob/main/text/MIT.txt) with the names credited in the published package manifest. No copyright year is assumed.
- The two Pulp packages share the same [repository revision and MIT license](https://github.com/sarah-quinones/pulp/blob/5eb07fd7b68edf0a5e19f71737d315f72a510295/LICENSE).
- Where Apache-2.0 is offered as a licensing option and no license file is packaged, the generator includes that license. It includes acknowledgements for the Rust SSH packages.
- NSIS is used to produce the installer with its zlib compressor. The packaging script includes the installed compiler's original COPYING file.

These materials remain under the terms stated by the respective authors.
