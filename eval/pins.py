"""Pinned upstream revisions and SHA-256 checksums for the model files we download.

The weights are redistributed under the licence texts in `licenses/weights/`, so a rebuild must get exactly the files those
texts were checked against. A download that does not match its checksum is an error, never a silent substitution. To move to a
newer upstream revision, change the revision here, download it, check the licence, then update the checksums.
"""
from __future__ import annotations

import hashlib
from pathlib import Path

CLIP_REPO = "Xenova/clip-vit-base-patch32"
CLIP_REVISION = "6b7c523703ae26e39be4b03774966f8571c7f523"
CLIP_SHA256 = {
    "onnx/vision_model_int8.onnx": "0ab0c1b3ace708e539633af1744d5a95247fe4e14d3e08ff197ef82a6cb9bd93",
    "onnx/text_model_int8.onnx": "18845f2ccc35223bb7fec403383a131154b11ac0918df25cf51986df5efd3a21",
    "tokenizer.json": "f7f3b7af117d467b58374797691a6438d3e6b9e9cef800dfd5dced7f697a90cd",
    "preprocessor_config.json": "6f638fb9401a6d6296feff533ee7efe657b787c49f954f82f5906b36ef2a1b1f",
    "config.json": "493ef57ff783e42d1530c91b53469b7fdf8db8a9c1408e86998fcb7899a4f495",
    "onnx/vision_model.onnx": "fd6e1402a588279d1723c7534d4bcba5bc0b14b47dfab0e46f8c47b8270d7d40",
}


def sha256_of(path: Path) -> str:
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def verify(root: Path, expected: dict[str, str], names: list[str]) -> None:
    """Raise if any of `names` (relative to `root`) is missing or does not match its pinned checksum."""
    bad = []
    for name in names:
        p = root / name
        if not p.is_file():
            bad.append(f"{name}: missing")
        elif (got := sha256_of(p)) != expected[name]:
            p.unlink()  # never leave a file that failed its check where a later run would take it for complete
            bad.append(f"{name}: SHA-256 {got} does not match the pinned {expected[name]}; deleted")
    if bad:
        raise ValueError("downloaded files do not match the pinned versions:\n  " + "\n  ".join(bad))
