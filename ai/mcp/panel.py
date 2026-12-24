"""Local human controls. The parent owns both ends of the private command pipe."""

from datetime import datetime
from io import BufferedReader
import json
from queue import Empty, Queue
import sys
from threading import Thread
import tkinter as tk
from tkinter import ttk

messages = Queue()


def receive():
    try:
        for line in BufferedReader(sys.stdin.buffer.raw):
            messages.put(json.loads(line))
    finally:
        messages.put({"event": "stop"})


def send(event, **fields):
    print(json.dumps({"event": event, **fields}), flush=True)


def stop():
    try:
        send("stop")
    finally:
        root.destroy()


def grant():
    send("grant", origin=origin.get().strip())


def revoke():
    selection = sites.curselection()
    if selection:
        send("revoke", origin=sites.get(selection[0]))


def clear():
    for child in confirmation.winfo_children():
        child.destroy()
    confirmation.image = None


def decide(identifier, allow):
    clear()
    send("decision", id=identifier, allow=allow)


def quoted(value):
    return json.dumps(value, ensure_ascii=True)


def confirm(message):
    clear()
    action = message["name"]
    identifier = message["id"]
    title = {"type": "Replace text", "click": "Click", "screenshot": "Share image"}[action]
    ttk.Label(confirmation, text=title + " on " + message["origin"],
              wraplength=420, font=("TkDefaultFont", 11, "bold")).pack(anchor="w")
    if action == "screenshot":
        image = tk.PhotoImage(data=message["image"], format="png")
        scale = max((image.width() + 419) // 420, (image.height() + 209) // 210, 1)
        confirmation.image = image.subsample(scale)
        ttk.Label(confirmation, image=confirmation.image).pack()
    else:
        details = "Page label " + quoted(message["label"])
        if message.get("destination"):
            details += "\nTarget " + message["destination"]
        if action == "type":
            details += "\nNew text " + quoted(message["text"])
        box = tk.Text(confirmation, height=5, width=48, wrap="word")
        box.insert("end", details)
        box.configure(state="disabled")
        box.pack(fill="x")
        ttk.Label(confirmation, wraplength=420, text=(
            "This can submit data, sign in, purchase, delete or download immediately."
        )).pack(anchor="w")
    buttons = ttk.Frame(confirmation)
    buttons.pack(fill="x", pady=6)
    ttk.Button(buttons, text="Reject", command=lambda: decide(identifier, False)).pack(side="left")
    ttk.Button(buttons, text="Allow once", command=lambda: decide(identifier, True)).pack(side="right")
    root.deiconify()
    root.lift()


def handle(message):
    event = message["event"]
    if event == "start":
        state.set("Agent control active")
        endpoint.set(message["url"])
        secret.set(message["token"])
    elif event == "sites":
        sites.delete(0, "end")
        for value in message["sites"]:
            sites.insert("end", value)
        origin.delete(0, "end")
        hint.set("Only the listed sites are available.")
    elif event == "invalid":
        hint.set("Enter an exact origin such as https://example.org")
    elif event == "clear":
        clear()
    elif event == "approve":
        confirm(message)
    elif event == "audit":
        stamp = datetime.now().strftime("%H:%M:%S")
        audit.insert("end", "  ".join([stamp, message["name"], message["status"]]))
        audit.see("end")


def poll():
    try:
        for _ in range(20):
            message = messages.get_nowait()
            if message["event"] == "stop":
                root.destroy()
                return
            handle(message)
    except Empty:
        pass
    except Exception:
        stop()
        return
    root.after(50, poll)


def show_secret():
    token.configure(show="" if reveal.get() else "*")


root = tk.Tk()
root.title("Marder Browser | Agent control")
root.attributes("-topmost", True)
root.protocol("WM_DELETE_WINDOW", stop)
frame = ttk.Frame(root, padding=12)
frame.pack(fill="both", expand=True)
state = tk.StringVar(value="Starting isolated browser")
bar = ttk.Frame(frame)
bar.pack(fill="x")
ttk.Label(bar, textvariable=state, font=("TkDefaultFont", 12, "bold")).pack(side="left")
tk.Button(bar, text="STOP", command=stop, bg="#a31728", fg="white",
          padx=20, pady=5).pack(side="right")
endpoint = tk.StringVar()
secret = tk.StringVar()
reveal = tk.BooleanVar()
ttk.Label(frame, text="MCP endpoint").pack(anchor="w")
ttk.Entry(frame, textvariable=endpoint, width=54, state="readonly").pack(fill="x")
ttk.Checkbutton(frame, text="Reveal session key", variable=reveal, command=show_secret).pack(anchor="w")
token = ttk.Entry(frame, textvariable=secret, show="*", state="readonly", exportselection=False)
token.pack(fill="x")
ttk.Label(frame, text="Site access", padding=(0, 8, 0, 0)).pack(anchor="w")
hint = tk.StringVar(value="All sites blocked, including banking, mail and password managers.")
ttk.Label(frame, textvariable=hint, wraplength=420).pack(anchor="w")
row = ttk.Frame(frame)
row.pack(fill="x")
origin = ttk.Entry(row)
origin.pack(side="left", fill="x", expand=True)
ttk.Button(row, text="Allow site", command=grant).pack(side="left")
ttk.Button(row, text="Revoke", command=revoke).pack(side="left")
sites = tk.Listbox(frame, height=3, exportselection=False)
sites.pack(fill="x", pady=4)
confirmation = ttk.Frame(frame)
confirmation.pack(fill="x")
ttk.Label(frame, text="Session activity").pack(anchor="w")
audit = tk.Listbox(frame, height=4)
audit.pack(fill="x")
Thread(target=receive, daemon=True).start()
root.after(50, poll)
send("ready")
root.mainloop()
