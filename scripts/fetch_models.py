"""Download and decompress the tinyasr models Murmur ships with.

usage: python scripts/fetch_models.py            # en-ru-uk default set
       python scripts/fetch_models.py fr-de      # extra language pack
"""
import gzip
import os
import shutil
import sys
import urllib.request

BASE = "https://raw.githubusercontent.com/dkaraush/tinyasr/main/models/"
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "src-tauri", "resources", "models")
COMMON = ["silero_vad.onnx.gz", "tinylid.bin.gz", "tinypar.tpar.gz"]
DEFAULT_ASR = ["en-ru-uk.tzf.gz"]


def fetch(name: str) -> None:
    out_dir = os.path.abspath(ROOT)
    os.makedirs(out_dir, exist_ok=True)
    gz_path = os.path.join(out_dir, name)
    final = os.path.join(out_dir, name[:-3] if name.endswith(".gz") else name)
    if os.path.exists(final):
        print(f"have   {os.path.basename(final)} ({os.path.getsize(final) // 1024} KiB)")
        return
    print(f"fetch  {name}")
    with urllib.request.urlopen(BASE + name) as r, open(gz_path + ".part", "wb") as f:
        shutil.copyfileobj(r, f)
    os.replace(gz_path + ".part", gz_path)
    if name.endswith(".gz"):
        with gzip.open(gz_path, "rb") as src, open(final, "wb") as dst:
            shutil.copyfileobj(src, dst)
        os.remove(gz_path)
    print(f"done   {os.path.basename(final)} ({os.path.getsize(final) // 1024} KiB)")


def main() -> None:
    models = COMMON + (sys.argv[1:] if len(sys.argv) > 1 else DEFAULT_ASR)
    for name in models:
        if not name.endswith(".gz"):
            name += ".gz"
        fetch(name)


if __name__ == "__main__":
    main()
