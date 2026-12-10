#!/bin/sh
# The reference engines installed beside rift's fixed copies, out of any checkout's target/ or
# working tree: endpoint, read-aloud and (on macOS) scribe and diarize built in release and renamed into
# place, transcribe synced from its lock into a venv of its own, not editable, and every model
# fetched here and now at its pin, so no engine fetches anything as it runs. Rerun to upgrade.
# Prints the `rift engine add` lines for this machine and runs none. $RIFT_ENGINES_PREFIX
# overrides ~/.local/libexec/rift (the suite's temp directory); $TRANSCRIBE_MODEL names a
# Moonshine directory already fetched, in place of fetching one under the prefix.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
prefix=${RIFT_ENGINES_PREFIX:-$HOME/.local/libexec/rift}
mkdir -p "$prefix"
cargo build --release --locked --manifest-path "$here/Cargo.toml" -p endpoint -p read-aloud
for bin in endpoint read-aloud; do
  # temp + rename, so a running engine keeps the file it mapped
  install -m 755 "$here/target/release/$bin" "$prefix/$bin.new"
  mv -f "$prefix/$bin.new" "$prefix/$bin"
done
UV_PROJECT_ENVIRONMENT="$prefix/transcribe" uv sync --project "$here/transcribe" --locked --no-dev --no-editable --quiet
# the Hugging Face models at their pinned revisions, into the hub cache the engines read
hf() { uv tool run --quiet --from huggingface_hub==2.4.0 hf download "$@" --quiet >/dev/null; }
hf Tinysoft/silero-vad-6.2 silero_vad.onnx --revision 3034960e5d3beb943b860ec0ea1a857bdae4ae96
hf pipecat-ai/smart-turn-v3 smart-turn-v3.2-cpu.onnx --revision f766f81d3cfdf7737ac64aad813d91bbfd56bf93
hf kyutai/pocket-tts-without-voice-cloning tts_b6369a24.safetensors tokenizer.json embeddings/alba.safetensors --revision 00eac05ed3d16bdc3f6b5d598874019c34a89214
# Phonon, read-aloud's other model (`--tts phonon`), and its voice catalog
hf gradium/phonon-31m-en config.json default-voice.safetensors model.safetensors tokenizer.json --revision 92741c5b07d085ff840e26fea8ce43110b87852f
hf gradium/phonon-voices --revision a0637bef1714e5a42545a52932fedd71ed9ed522 --include voices.jsonl --include 'voices/*'
# Moonshine as the locked moonshine-voice pins it (its manifest, each file's size and CRC32C)
fetch='import sys; from pathlib import Path; from moonshine_voice import ModelArch, get_model_for_language as get
print(get("en", ModelArch.MEDIUM_STREAMING, cache_root=Path(sys.argv[1]))[0])'
model=${TRANSCRIBE_MODEL:-$("$prefix/transcribe/bin/python" -c "$fetch" "$prefix/models")}
host=$(scutil --get LocalHostName 2>/dev/null | tr '[:upper:]' '[:lower:]' || true)
host=${host:-<name>}
echo "rift engine add turn -- $prefix/endpoint ear-$host"
echo "rift engine add words -- $prefix/transcribe/bin/transcribe ear-$host --model $model"
echo "rift engine add speech -- $prefix/read-aloud mouth-$host"
echo "rift engine add speech -- $prefix/read-aloud mouth-$host --tts phonon  # in place of Pocket"
# scribe, macOS with Swift 6.2 or later, else skipped in one line: built in release at its
# Package.resolved pin, Parakeet Ultra and the CTC 110M vocabulary model fetched at their pins
# into one --model directory
if ! "$here/scribe/supported.sh"; then
  echo "scribe: skipped: macOS with Swift 6.2 or later only" >&2
else
  swift build -c release --disable-keychain --force-resolved-versions --quiet \
    --package-path "$here/scribe"
  install -m 755 "$here/scribe/.build/release/scribe" "$prefix/scribe.new"
  mv -f "$prefix/scribe.new" "$prefix/scribe"
  parakeet=$prefix/models/parakeet
  hf FluidInference/parakeet-ultra-coreml --revision 95eaa59a39d4394f047a4dc5cce480388a60d1b6 \
    --local-dir "$parakeet/parakeet-ultra" --include '*.mlmodelc/*' --include '*.json'
  hf FluidInference/parakeet-ctc-110m-coreml --revision accdafd8cf8a2ff1cabe3c11e54416b405d409aa \
    --local-dir "$parakeet/parakeet-ctc-110m-coreml" --include 'AudioEncoder.mlmodelc/*' \
    --include 'MelSpectrogram.mlmodelc/*' --include config.json --include special_tokens_map.json \
    --include tokenizer.json --include tokenizer_config.json --include vocab.json
  echo "rift engine add words -- $prefix/scribe ear-$host --model $parakeet  # in place of transcribe"
fi
# diarize, the same condition: built at its Package.resolved pin, LS-EEND (DIHARD III, 100 ms)
# and the WeSpeaker embedder with its segmentation model fetched at their pins into one --model
# directory; its profiles are enrolled by hand (`diarize enrol`), never here
if ! "$here/diarize/supported.sh"; then
  echo "diarize: skipped: macOS with Swift 6.2 or later only" >&2
else
  swift build -c release --disable-keychain --force-resolved-versions --quiet \
    --package-path "$here/diarize"
  install -m 755 "$here/diarize/.build/release/diarize" "$prefix/diarize.new"
  mv -f "$prefix/diarize.new" "$prefix/diarize"
  voices=$prefix/models/diarize
  hf FluidInference/ls-eend-coreml --revision 28ce1b1f8ef186729df63b3886fbaae7bc10c4a1 \
    --local-dir "$voices/ls-eend" --include 'optimized/dih3/100ms/ls_eend_dih3_100ms.mlmodelc/*'
  hf FluidInference/speaker-diarization-coreml --revision 7eab74f3463c736418d0eb10296261ae581146c9 \
    --local-dir "$voices/speaker-diarization" --include 'pyannote_segmentation.mlmodelc/*' \
    --include 'wespeaker_v2.mlmodelc/*'
  echo "rift engine add talkers -- $prefix/diarize ear-$host --model $voices --profiles $HOME/.config/diarize"
fi
