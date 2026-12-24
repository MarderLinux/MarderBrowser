"""Exercise the native controls with a hidden window and synthetic pipe messages."""

import base64
from contextlib import redirect_stdout
from io import StringIO
import json
from pathlib import Path
import runpy
import tkinter as tk
from unittest.mock import patch


def button(parent, label):
    for child in parent.winfo_children():
        if "text" in child.keys() and child.cget("text") == label:
            return child
        found = button(child, label)
        if found is not None:
            return found
    return None


root = tk.Tk()
root.withdraw()
output = StringIO()
script = Path(__file__).resolve().parents[1] / "ai" / "mcp" / "panel.py"
with patch("tkinter.Tk", return_value=root), patch("threading.Thread.start"), \
        patch.object(root, "mainloop"), patch.object(root, "deiconify"), redirect_stdout(output):
    panel = runpy.run_path(str(script))
    handle = panel["handle"]
    handle({"event": "start", "url": "http://127.0.0.1", "token": "test"})
    assert panel["token"].cget("show") == "*"
    panel["origin"].insert(0, "https://example.org")
    button(root, "Allow site").invoke()
    handle({"event": "sites", "sites": ["https://example.org"]})
    panel["sites"].selection_set(0)
    button(root, "Revoke").invoke()
    request = {"event": "approve", "id": "test", "name": "type", "origin": "https://example.org",
               "text": "never log", "label": "Page\nlabel"}
    handle(request)
    button(root, "Reject").invoke()
    assert button(root, "Allow once") is None
    handle({**request, "id": "again"})
    button(root, "Allow once").invoke()
    photo = tk.PhotoImage(width=2, height=2)
    image = base64.b64encode(root.tk.call(str(photo), "data", "-format", "png")).decode("ascii")
    handle({**request, "name": "screenshot", "image": image})
    assert panel["confirmation"].image.width() == 2
    handle({"event": "clear"})
    assert button(root, "Allow once") is None
    handle({"event": "audit", "name": "type", "status": "blocked"})
    assert "never log" not in panel["audit"].get(0)
    button(root, "STOP").invoke()
events = [json.loads(line) for line in output.getvalue().splitlines()]
assert events == [
    {"event": "ready"},
    {"event": "grant", "origin": "https://example.org"},
    {"event": "revoke", "origin": "https://example.org"},
    {"event": "decision", "id": "test", "allow": False},
    {"event": "decision", "id": "again", "allow": True},
    {"event": "stop"},
]
print("Native panel checks passed")
