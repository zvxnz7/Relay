# Bundled media runtime

Desktop installers include a separate FFmpeg executable. Relay invokes it as a
child process and prefers hardware encoders when their probes succeed. The
bundled software fallback uses OpenH264. Windows and Linux x64 builds are pinned
to the BtbN monthly release in `scripts/prepare-media.mjs`, with SHA-256 checks
before extraction. Other architectures currently require a separately built
runtime.

The bundled directory contains the FFmpeg license notice, build configuration,
LGPLv3 and GPLv3 texts, and the upstream source revisions. The release workflow
attaches matching FFmpeg and OpenH264 source archives and the pinned BtbN build
recipes to the draft release. `scripts/prepare-media-sources.mjs` verifies the
archives.

Before publishing a release, review the complete list of linked libraries in
`FFMPEG-BUILD.txt` and the upstream build recipes. Supply the corresponding source
and notices required by each included library. The attached archives cover
FFmpeg, OpenH264 and the build recipes, and do not contain every dependency's
source. Review any codec patent obligations in the jurisdictions where the
installer will be distributed.

See the [FFmpeg license guidance](https://ffmpeg.org/legal.html), the
[BtbN build project](https://github.com/FFmpeg-Builds/FFmpeg-Builds) and
[OpenH264](https://github.com/cisco/openh264).
