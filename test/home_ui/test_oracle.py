"""Paths shared by the historical Home grid and tab recorders."""
from pathlib import Path

HERE = Path(__file__).resolve().parent
SDK = HERE.parents[1] / "freeink-sdk/libs/ui/FreeInkUI"
