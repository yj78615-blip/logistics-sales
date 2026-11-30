import sys
from pathlib import Path

# Put the repo root on sys.path so `from ingest.db import ...` works from ingest/.
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
