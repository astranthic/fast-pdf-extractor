"""The model files of `fast-pdf-extractor[ocr]`: PaddleOCR's small networks
(Apache 2.0, see NOTICE). Nothing is downloaded when they are used."""
import os

__version__ = "0.4.0"

FOLDER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "models")
# Recognisers for other scripts than the Latin, Chinese and Japanese of `rec`.
SCRIPTS = tuple(s for s in ("arabic",) if os.path.exists(os.path.join(FOLDER, s + ".onnx")))
RIGHT_TO_LEFT = ("arabic",)
