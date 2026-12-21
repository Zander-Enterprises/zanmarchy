# Local model inventory

Run `zanmarchy models install --all --dry-run` for a preview, `zanmarchy models status`
for file presence and `zanmarchy models verify` for SHA-256 checks. All three use
local data only and use Bash, jq and sha256sum. Other install forms exit 2 until #38.
Keep weights outside Git.

## Sources and estimates

`manifest.json` uses Ollama library tags (the 4B tag follows OL1 in the
[plan](../docs/plans/zanmarchy.md)) and proposed relative ComfyUI filenames for
the Z-Image Turbo and FLUX.2 Klein 4B diffusion weights. Confirm filenames and
published artifacts before downloading. The estimates cover the named weights
only, excluding shared encoders and decoders. They are planning figures based on
roughly four bits per parameter plus quantization overhead for text, two bytes
per parameter for images, and an allowance for runtime buffers. Klein's 12 GiB
comes from Omarchy's runtime as recorded in the plan. ComfyUI measurements
remain open in #32.

Fit compares the estimate to total RAM (MemTotal in /proc/meminfo, override
ZANMARCHY_MEMINFO) and the largest single dedicated GPU. Both must suffice for
`fits`. When only RAM suffices, Ollama can offload layers to the CPU
(`fits_with_offload`). ComfyUI stays `too_big`. Insufficient RAM gives
`too_big` with known readings. Missing readings give `unknown`. Estimates
ignore other workloads and context length.

`gpus` lists name (device label), vendor, mib (MiB or null) and source.
`gpu_source` identifies the selected reading or is null. Compare DRM cards
under `${ZANMARCHY_SYSFS:-/sys}/class/drm` (source `drm`) with NVIDIA devices
reported by read-only `nvidia-smi` (two-second timeout, source `nvidia-smi`).
AMD mem_info_vram_total can describe a BIOS RAM carve-out on an APU. Count
it only with a nonempty board_name or boot_vga equal to 0. This heuristic
can miss a primary discrete card or misclassify a secondary integrated GPU.
ZANMARCHY_GPU_MIB overrides selection in MiB (source `override`). An invalid
override gives unknown even when hardware readings exist.

`lock.json` maps each source to `unpinned` until the owner pins it before
downloading. Use `sha256:` followed by 64 lowercase hex digits over the exact
Ollama manifest bytes or ComfyUI file. Ollama verification also hashes the config
and every layer against that manifest. A different image version cannot be
distinguished from corruption by file hash alone.

- Use OLLAMA_MODELS from the command environment first, then the system
  service's setting from `systemctl show ollama.service -p Environment --value`.
  Otherwise resolve the unit's User property through `getent passwd` and append
  `.ollama/models` to its home. Last, look under `/var/lib/ollama` (including
  `.ollama/models` and `models`) and `/usr/share/ollama/.ollama/models`.
  No Ollama daemon query or pull is needed. Look under
  `manifests/*/library/<model>/<tag>` and `blobs/sha256-<hex>`.
- COMFYUI_MODELS defaults to `~/ComfyUI/models`.
- Cases for #13 include a local tag with ordinary config (allowed), a nonempty
  remote_host in the config, remote_model in the installed manifest or catalog,
  and tags `tiny:cloud` and `tiny:v1-cloud` (all rejected). Check nested metadata
  even when the serving endpoint is local.

## JSON for #39

Append `--json` for the [version 1 envelope](../docs/apply.md#the---json-envelope)
with command `models`. Data contains action (install, status or verify),
estimates (true), ram_gib and gpu_gib (numbers or null), total_download_gib
(sum for missing models only, before blob reuse), and models in manifest order.
Each row carries name, purpose, runner, source, download_gib, memory_gib,
fit (fits, fits_with_offload, too_big or unknown) and state.

Status and preview accept installed and missing. Installed means present without
hashing. Verify succeeds only for ok and can also report missing,
unpinned, wrong_version (manifest mismatch) or damaged. Even without a pin,
verify checks Ollama blobs against the local manifest. Damage takes precedence.
Intact unpinned entries carry the message "unpinned, can't verify" because the
version is unknown. An unpinned ComfyUI file has no reference hash.
An inaccessible model folder fails as unreadable and adds no download size. All actions fail for
rejected_cloud, ambiguous (multiple matching registries) or damaged (including
invalid metadata or incomplete blobs). Fit is advisory. Check failures exit 1
with rows retained. Inventory load failures return null data.

## Validation limits

No live runner, real weights, hardware fit or download was tested. Real
ComfyUI filenames and download sources remain unconfirmed. The Ollama folder lookup
and the APU rule were tested only with stub `systemctl`/`getent` and fake sysfs, not
a real Ollama service or real AMD, NVIDIA or hybrid hardware.

tests/models runs in a bubblewrap fake HOME and uses a fake HOME, fake
sysfs and PATH stubs for systemctl, getent, ollama and nvidia-smi.
