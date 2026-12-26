# Actual native Panel source fixture

The optional `Native Panel integration` workflow builds the production Panel
under test and the exact public Lawn compositor `ea549f9b44c1774728876da82c3249c24222059e`
with its exact Toolkit `6e6d8d84eb244cd2f2b67abc627f556a378a10b1`. The
compositor's BSD-3-Clause license is retained in `LICENSE.compositor`; the
Chromium-adapted server context retains its original `LICENSE.chromium`.
The checked-in patches are deliberately applied **only in the disposable
pinned source checkout**: a two-phase status metadata/producer bootstrap,
idle supervised transport retirement, and real test fixture. They are not
bundled production compositor code, a patched host session, or a public
privilege bypass. The patches preserve the existing locked dependencies.

The fixture starts the real GPUI Panel binary over an inherited anonymous
Wayland socket, activates the exact actual supervised child pidfd lease,
runs the production compositor's headless runtime and ordinary source
protocol owners, and uses actual scene and seat pointer events. It checks
mapped layer geometry, producer metadata before a slot, measured live
status placement, focused source-menu opening and precisely one leaf action,
seat revocation/re-admission, actual production child stop/reap, idle
connection EOF and terminal server shutdown. It runs the exact unit and
subprocess test names in `tests.txt`, asserting one actual successful test
per invocation; no test filtering or generated data is accepted as a pass.

The hosted job is fresh and bounded. Tests run as an unprivileged user with
no inherited display or real system/session bus, no additional capabilities,
software Vulkan lavapipe only, no DRM/KMS/seat privileges or hardware. No
private credentials or external desktop service activation are used.
The workflow retains actual build/test logs, toolchain, revisions, Git tree and binary
hashes. The exact **Panel Toolkit** checkout from the client preparation pin
is independent of the unchanged compositor Toolkit; the runner checks its
clean HEAD before and after preparation and records both input trees. Manual
fixture callers must pass `LAWN_PANEL_TOOLKIT_REV` in addition to the existing
compositor pin environment. This is genuine native protocol/process qualification, **not** a
physical display or compositor glass pixel test, battery measurement,
complete production session startup, or published compatibility fix.
The source patches are included to make the current compatibility prerequisite
and its test reproducible until the production compositor adopts it.

The exact published Panel production source c12a0113 and these isolated
prerequisites passed all three real subprocess modes locally: production
stop/reap (9.87 s), cooperative lease EOF (code 0/no signal, 7.14 s), and
cooperative terminal server shutdown (code 0/no signal, 7.92 s). The
server idle/ready-peer/immediate-shutdown regressions also passed. The
actual production binary SHA-256 was
`7b94f2ef743eeb1f7cfd47cbc13de402943adb6da2365a2dee2dcf5ae5bff080`.
The independent hosted lane repeats the actual build and fixture; local
success is not a claim that the hosted run has already completed.

The exact pre-migration Panel baseline `f88f307fd1ea2799f368b933fccc700be277fa67`
also passed the [hosted native lane](https://github.com/os-medusa/lawn-panel/actions/runs/51897381401).
The popup-host migration does not replace this existing server fixture or
claim that earlier pass for the new binary. Additional real native acceptance
should exercise a tall near-edge popup (nonzero mapped extent, original
flip/slide and visible scrolled final row) and a nested submenu whose
dismissal leaves the actual parent mapped, including fractional outputs.
The local GPUI headless tests exercise the corresponding client options,
reachability and nested window lifecycle; those are not a fresh compositor
qualification.
