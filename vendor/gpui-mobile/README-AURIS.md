# Auris GPUI Mobile fork

The crate sources, manifest, and licenses are from [GPUI Mobile revision
5f6afdb](https://github.com/itsbalamurali/gpui-mobile/tree/5f6afdb570ac2d14f239c8b1e81e483392e9afdd).
Auris uses this copy under the Apache 2.0 license offered by upstream.

The Android window turns two contacts into GPUI pinch events. It cancels
the first single-contact gesture when a second contact arrives and waits
until all contacts lift before delivering another tap. The editor consumes
the same pinch event type that the upstream iOS backend emits.
