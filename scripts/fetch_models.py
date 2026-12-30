"""Download and decompress the tinyasr models Murmur ships with.

usage: python scripts/fetch_models.py            # en-ru-uk default set
       python scripts/fetch_models.py fr-de      # extra language pack
"""
import gzip
import hashlib
import os
import shutil
import sys
import urllib.request

BASE = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models/"
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src-tauri", "resources", "models")
COMMON = ["silero_vad.onnx.gz", "tinylid.bin.gz", "tinypar.tpar.gz"]
DEFAULT_ASR = ["en-ru-uk.tzf.gz"]

# SHA-256 of the decompressed files shipped in src-tauri/resources/models.
# Extra language packs are not pinned here and are skipped by the check.
EXPECTED_SHA256 = {
    "en-ru-uk.tzf": "78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69",
    "silero_vad.onnx": "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
    "tinylid.bin": "fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc",
    "tinypar.tpar": "0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9",
}


class ChecksumError(Exception):
    """Raised when a model file does not match its pinned SHA-256."""


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_sha256(path: str, expected: str) -> None:
    """Raise ChecksumError unless `path` hashes to `expected` (hex, any case)."""
    actual = sha256_file(path)
    if actual != expected.strip().lower():
        raise ChecksumError(
            f"SHA-256 mismatch for {os.path.basename(path)}: "
            f"expected {expected.strip().lower()}, got {actual}"
        )


def fetch(name: str) -> None:
    out_dir = os.path.abspath(ROOT)
    os.makedirs(out_dir, exist_ok=True)
    gz_path = os.path.join(out_dir, name)
    final = os.path.join(out_dir, name[:-3] if name.endswith(".gz") else name)
    base = os.path.basename(final)
    expected = EXPECTED_SHA256.get(base)
    if os.path.exists(final):
        if expected is not None:
            try:
                verify_sha256(final, expected)
            except ChecksumError as e:
                print(f"ERROR  existing {base} failed verification: {e}", file=sys.stderr)
                print(f"       left the existing file untouched: {final}", file=sys.stderr)
                print("       Delete that file to download it again, or update EXPECTED_SHA256 in", file=sys.stderr)
                print("       scripts/fetch_models.py if the upstream model changed intentionally.", file=sys.stderr)
                raise SystemExit(1)
        else:
            print(f"note   {base} has no pinned SHA-256; skipping verification")
        print(f"have   {base} ({os.path.getsize(final) // 1024} KiB)")
        return
    print(f"fetch  {name}")
    with urllib.request.urlopen(BASE + name) as r, open(gz_path + ".part", "wb") as f:
        shutil.copyfileobj(r, f)
    os.replace(gz_path + ".part", gz_path)
    if name.endswith(".gz"):
        with gzip.open(gz_path, "rb") as src, open(final, "wb") as dst:
            shutil.copyfileobj(src, dst)
        os.remove(gz_path)
    if expected is not None:
        try:
            verify_sha256(final, expected)
        except ChecksumError as e:
            os.remove(final)
            print(f"ERROR  downloaded {name} failed verification: {e}", file=sys.stderr)
            print(f"       deleted the freshly extracted file: {final}", file=sys.stderr)
            print("       Nothing was kept. If upstream changed the model intentionally, update", file=sys.stderr)
            print("       EXPECTED_SHA256 in scripts/fetch_models.py after reviewing the new file.", file=sys.stderr)
            raise SystemExit(1)
    else:
        print(f"note   {base} has no pinned SHA-256; skipping verification")
    print(f"done   {base} ({os.path.getsize(final) // 1024} KiB)")


def main() -> None:
    models = COMMON + (sys.argv[1:] if len(sys.argv) > 1 else DEFAULT_ASR)
    for name in models:
        if not name.endswith(".gz"):
            name += ".gz"
        fetch(name)


if __name__ == "__main__":
    main()
