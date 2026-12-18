"""Refresh the short-trial tables."""
import runpy
from pathlib import Path

runpy.run_path(str(Path(__file__).with_name("report.py")))
