"""Single-stream baseline in its own process for consistent timing and RSS."""
import os
import shutil
import sys
import urllib.request

with urllib.request.urlopen(sys.argv[1], timeout=30) as response, open(sys.argv[2], "wb") as file:
    shutil.copyfileobj(response, file, length=65536)
    file.flush()
    os.fsync(file.fileno())
