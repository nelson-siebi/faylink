"""Optional native Tk desktop shell. Rust HTTP queue with an optional separate protocol lane."""
import argparse
import json
import os
import sys
import time
import queue
import subprocess
import threading
import tkinter as tk
from pathlib import Path
from tkinter import ttk, messagebox, filedialog, simpledialog
from local_catalog import add_download, catalog, revoke_download, session_tasks, validate_session_url, take_browser_proposal
from native_notices import NativeNotices, child_environment
from extra_transfers import ExtraTransfers
from extra_journal import RETRYABLE

MAX_REPLY = 1024 * 1024 + 1
STATES = {
    "Queued": "En attente", "Running": "En cours", "Pausing": "Mise en pause",
    "Paused": "En pause", "Cancelling": "Annulation", "Cancelled": "Annulé",
    "Completed": "Terminé", "CompletedPreviously": "Terminé précédemment",
    "Failed": "Échec", "NeedsReview": "À vérifier", "AwaitingSource": "Source requise",
}
PRIORITIES = {"Low": "Basse", "Normal": "Normale", "High": "Haute"}


def human_bytes(value):
    if value is None:
        return "—"
    number = int(value)
    for unit in ("o", "Kio", "Mio", "Gio", "Tio"):
        if number < 1024 or unit == "Tio":
            return f"{number:.0f} {unit}" if unit == "o" else f"{number:.1f} {unit}"
        number /= 1024


def human_eta(value):
    if value is None:
        return "—"
    seconds = int(value)
    hours, seconds = divmod(seconds, 3600)
    minutes, seconds = divmod(seconds, 60)
    return f"{hours} h {minutes:02d} min" if hours else f"{minutes} min {seconds:02d} s"


class Desktop:
    def __init__(self, root, args):
        self.root = root
        self.manifest = Path(args.manifest).resolve()
        self.workspace_root = Path(args.queue_state).resolve() / "workspaces"
        self.names = catalog(self.manifest)
        self.session_keys = session_tasks(self.manifest)
        self.inbox = Path.home() / ".faylink" / "browser-inbox"
        self.browser_enabled = self.manifest == (Path.home() / ".faylink" / "authorized.tsv").resolve()
        if self.browser_enabled:
            self.inbox.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.process = subprocess.Popen(
            [str(Path(args.bridge).resolve()), str(Path(args.engine).resolve()),
             str(Path(args.manifest).resolve()), str(Path(args.queue_state).resolve()), str(args.max_tasks)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, encoding="utf-8", bufsize=1,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            env=child_environment(),
        )
        self.commands = queue.Queue(maxsize=1)
        self.results = queue.Queue(maxsize=1)
        self.busy = False
        self.closing = False
        self.fresh = False
        self.rows = {}
        self.extra_rows = {}
        self.native_notices = NativeNotices()
        self.extra = ExtraTransfers(args.engine, Path(args.queue_state).resolve() / "optional")
        self.notify_enabled = tk.BooleanVar(value=False)
        self.auto_browser_review = tk.BooleanVar(value=False)
        self.review_scheduled = False
        self.selected = None
        self.root.title("Faylink — Gestionnaire de téléchargements")
        self.root.geometry("1060x650")
        self.root.minsize(860, 480)
        self.root.configure(bg="#121923")
        self.style()
        self.build()
        threading.Thread(target=self.worker, daemon=True).start()
        self.root.protocol("WM_DELETE_WINDOW", self.close)
        self.root.after(80, self.receive)
        self.send({"op": "refresh"})

    def style(self):
        style = ttk.Style(self.root)
        style.theme_use("clam")
        style.configure(".", background="#121923", foreground="#e8edf4", font=("Segoe UI", 10))
        style.configure("TFrame", background="#121923")
        style.configure("Panel.TFrame", background="#1c2735")
        style.configure("TLabel", background="#121923", foreground="#d9e2ef")
        style.configure("Header.TLabel", font=("Segoe UI", 23, "bold"), foreground="#f3f7fb")
        style.configure("Muted.TLabel", foreground="#8ea4bb")
        style.configure("TButton", padding=(10, 7), background="#243449", foreground="#f4f7fc", borderwidth=0)
        style.map("TButton", background=[("active", "#375571"), ("disabled", "#202a37")],
                  foreground=[("disabled", "#78899b")])
        style.configure("Accent.TButton", background="#2c76d2", foreground="#fff")
        style.configure("Treeview", background="#1c2735", fieldbackground="#1c2735",
                        foreground="#e8edf4", rowheight=35, borderwidth=0)
        style.configure("Treeview.Heading", background="#26394d", foreground="#c8d7e8", padding=9)
        style.map("Treeview", background=[("selected", "#294f78")])
        style.configure("Horizontal.TProgressbar", troughcolor="#26394d", background="#5db6ed")

    def build(self):
        body = ttk.Frame(self.root, padding=24)
        body.pack(fill="both", expand=True)
        heading = ttk.Frame(body)
        heading.pack(fill="x", pady=(0, 20))
        ttk.Label(heading, text="Faylink", style="Header.TLabel").pack(side="left")
        self.connection = ttk.Label(heading, text="Connexion…", style="Muted.TLabel")
        self.connection.pack(side="right")
        bar = ttk.Frame(body)
        bar.pack(fill="x", pady=(0, 12))
        self.catalog_keys = list(self.names)
        self.catalog = ttk.Combobox(bar, state="readonly", width=20,
            values=[f"{self.names[key]}  ·  {key.lstrip('0')}" for key in self.catalog_keys])
        self.catalog.pack(side="left", padx=(0, 8))
        self.catalog.bind("<<ComboboxSelected>>", lambda _event: self.controls())
        if self.catalog_keys:
            self.catalog.current(0)
        self.add = ttk.Button(bar, text="Ajouter", style="Accent.TButton", command=self.submit)
        self.add.pack(side="left")
        self.revoke = ttk.Button(bar, text="Oublier le lien", command=self.revoke_link)
        self.revoke.pack(side="left", padx=(8, 0))
        self.new = ttk.Button(bar, text="Nouveau lien", style="Accent.TButton", command=self.new_download)
        self.new.pack(side="left", padx=(8, 0))
        self.private = ttk.Button(bar, text="Lien privé", command=lambda: self.new_download(private=True))
        self.private.pack(side="left", padx=(8, 0))
        self.browser = ttk.Button(bar, text="Lien navigateur", command=self.browser_download)
        self.browser.pack(side="left", padx=(8, 0))
        actions_bar = ttk.Frame(body)
        actions_bar.pack(fill="x", pady=(0, 12))
        self.buttons = {}
        for label, op in (("Pause", "pause"), ("Reprendre", "resume"), ("Annuler", "cancel"), ("Retirer", "forget")):
            button = ttk.Button(actions_bar, text=label, command=lambda action=op: self.action(action))
            button.pack(side="left", padx=(8, 0))
            self.buttons[op] = button
        self.extra_button = ttk.Button(actions_bar, text="Média / FTP", command=self.extra_download)
        self.extra_button.pack(side="left", padx=(8, 0))
        self.priority = ttk.Combobox(actions_bar, values=("Basse", "Normale", "Haute"), width=9, state="readonly")
        self.priority.current(1)
        self.priority.pack(side="right")
        self.priority.bind("<<ComboboxSelected>>", self.set_priority)
        filter_bar = ttk.Frame(body)
        filter_bar.pack(fill="x", pady=(0, 12))
        self.search = tk.StringVar()
        ttk.Label(filter_bar, text="Rechercher").pack(side="left")
        ttk.Entry(filter_bar, textvariable=self.search, width=26).pack(side="left", padx=(8, 16))
        self.filter = ttk.Combobox(filter_bar, values=("Tous", "Actifs", "À vérifier", "Terminés"), state="readonly", width=12)
        self.filter.current(0)
        self.filter.pack(side="left")
        self.filter.bind("<<ComboboxSelected>>", lambda _event: self.draw_rows())
        self.search.trace_add("write", lambda *_: self.draw_rows())
        self.summary = ttk.Label(filter_bar, style="Muted.TLabel")
        self.summary.pack(side="right")
        grid = ttk.Frame(body)
        grid.pack(fill="both", expand=True)
        columns = ("file", "state", "priority", "progress", "bytes", "rate", "eta")
        self.tree = ttk.Treeview(grid, columns=columns, show="headings", selectmode="browse")
        for col, title, width in zip(columns, ("Fichier", "État", "Priorité", "Progression", "Octets", "Débit observé", "Temps restant"),
                                     (230, 140, 80, 95, 95, 110, 105)):
            self.tree.heading(col, text=title)
            self.tree.column(col, width=width, minwidth=70, stretch=(col == "file"))
        scrollbar = ttk.Scrollbar(grid, orient="vertical", command=self.tree.yview)
        self.tree.configure(yscrollcommand=scrollbar.set)
        scrollbar.pack(side="right", fill="y")
        self.tree.pack(side="left", fill="both", expand=True)
        self.tree.bind("<<TreeviewSelect>>", self.selection)
        details = ttk.Frame(body, padding=(0, 14))
        details.pack(fill="x")
        self.detail = ttk.Label(details, text="Sélectionner un téléchargement pour suivre sa progression.")
        self.detail.pack(anchor="w")
        self.progress = ttk.Progressbar(details, maximum=100, mode="determinate")
        self.progress.pack(fill="x", pady=(9, 5))
        self.durable = ttk.Label(details, text="", style="Muted.TLabel")
        self.durable.pack(anchor="w")
        self.status = ttk.Label(body, text="Prêt", style="Muted.TLabel")
        self.status.pack(fill="x")
        extra_bar = ttk.Frame(body)
        extra_bar.pack(fill="x", pady=(5, 0))
        self.extra_status = ttk.Label(extra_bar, text="Média / FTP : historique indisponible" if self.extra.journal_error else "Média / FTP : prêt", style="Muted.TLabel")
        self.extra_status.pack(side="left")
        self.extra_history_button = ttk.Button(extra_bar, text="Historique", command=self.extra_history)
        self.extra_history_button.pack(side="right", padx=(4, 0))
        self.extra_auth = ttk.Button(extra_bar, text="HTTPS privé", command=lambda: self.extra_download(authenticated=True))
        self.extra_auth.pack(side="right", padx=(4, 0))
        self.extra_cancel = ttk.Button(extra_bar, text="Annuler Média / FTP", command=self.cancel_extra)
        self.extra_cancel.pack(side="right")
        ttk.Checkbutton(body, text="Notifications système (optionnelles)", variable=self.notify_enabled).pack(anchor="w", pady=(6, 0))
        review = ttk.Checkbutton(body, text="Ouvrir automatiquement les propositions du navigateur",
                                 variable=self.auto_browser_review)
        review.pack(anchor="w")
        if not self.browser_enabled:
            review.state(["disabled"])
        self.controls()

    def send(self, command):
        if self.busy or self.closing:
            return False
        self.busy = True
        self.commands.put_nowait(command)
        self.controls()
        return True

    def worker(self):
        try:
            while True:
                command = self.commands.get()
                self.process.stdin.write(json.dumps(command) + "\n")
                self.process.stdin.flush()
                if command["op"] == "shutdown":
                    self.process.wait(timeout=35)
                    break
                line = self.process.stdout.readline(MAX_REPLY)
                if not line.endswith("\n") or len(line) >= MAX_REPLY:
                    raise RuntimeError("bridge_closed")
                self.results.put(json.loads(line))
        except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired):
            self.results.put({"fatal": True})
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait()
            self.process.stdin.close()
            self.process.stdout.close()

    def receive(self):
        result = self.extra.poll()
        if result:
            state, count = result
            labels = {"completed": f"Terminé · {human_bytes(count)}", "failed": "Échec · vérifier le lien et la destination", "cancelled": "Annulé"}
            self.extra_status.configure(text="Média / FTP : " + labels[state] + (" · historique indisponible" if self.extra.journal_error else ""))
            self.draw_rows()
        elif self.extra.active and not self.extra.cancel_event.is_set():
            stage, done, total = self.extra.snapshot()
            labels = {"connect": "Connexion…", "manifest": "Lecture du manifeste…",
                      "parts": f"Fragments complets : {done}/{total}",
                      "assemble": f"Assemblage : {human_bytes(done)}",
                      "receive": f"Octets reçus : {human_bytes(done)}"}
            self.extra_status.configure(text="Média / FTP : " + labels[stage])
        try:
            view = self.results.get_nowait()
        except queue.Empty:
            view = None
        if view is not None:
            self.busy = False
            if view.get("fatal"):
                self.fresh = False
                self.connection.configure(text="Déconnecté")
                self.status.configure(text="Le moteur est inaccessible. Relancez l’application.")
            else:
                self.render(view)
            self.controls()
        if self.closing:
            if self.extra.active:
                self.root.after(80, self.receive)
                return
            if not getattr(self, "shutdown_timer", False):
                self.shutdown_timer = True
                self.root.after(37000, self.force_close)
            if self.process.poll() is not None:
                self.extra.close()
                self.root.destroy()
                return
            if not self.busy:
                self.busy = True
                try:
                    self.commands.put_nowait({"op": "shutdown"})
                except queue.Full:
                    pass
        elif not self.busy and not getattr(self, "dialog_open", False) and self.process.poll() is None:
            if (self.browser_enabled and self.fresh and self.auto_browser_review.get()
                    and not self.review_scheduled and (self.inbox / "pending").is_file()):
                self.review_scheduled = True
                self.root.after_idle(self.review_browser)
            # Poll continuously, but do not queue overlapping commands.
            if not getattr(self, "poll_pending", False):
                self.poll_pending = True
                self.root.after(700, self.refresh)
        self.root.after(80, self.receive)

    def refresh(self):
        self.poll_pending = False
        if not getattr(self, "dialog_open", False):
            self.send({"op": "refresh", "task": self.selected if self.selected in self.rows else None})

    def render(self, view):
        self.fresh = bool(view.get("fresh"))
        self.connection.configure(text=f"Connecté · protocole {view.get('protocol')}" if self.fresh else "État à actualiser")
        self.rows = {row["task"]: row for row in view.get("rows", [])}
        self.draw_rows()
        if self.notify_enabled.get():
            self.native_notices.offer(view.get("notices", []), view.get("dropped", 0))
        if view.get("error"):
            self.status.configure(text=f"Commande refusée : {view['error']}")
        elif view.get("notices"):
            notice = view["notices"][-1]
            self.status.configure(text=f"{self.names.get(notice['task'], notice['task'])} : {notice['kind']}")
        elif not self.fresh:
            self.status.configure(text="Actualisation requise")

    def draw_rows(self):
        active = {"Queued", "Running", "Pausing", "Cancelling"}
        attention = {"AwaitingSource", "Paused", "NeedsReview", "Failed"}
        finished = {"Completed", "CompletedPreviously", "Cancelled"}
        groups = {1: active, 2: attention, 3: finished}
        group = groups.get(self.filter.current())
        query = self.search.get().casefold().strip()
        rows = {key: row for key, row in self.rows.items()
                if (group is None or row["state"] in group)
                and query in self.names.get(key, key).casefold()}
        try:
            self.extra_rows = {f"extra:{row['id']}": row for row in self.extra.history()}
        except ValueError:
            self.extra_rows = {}
        optional_states = {"running": "Running", "completed": "Completed", "failed": "Failed",
                           "cancelled": "Cancelled", "interrupted": "NeedsReview"}
        optional = {key: row for key, row in self.extra_rows.items()
                    if (group is None or optional_states.get(row["state"], "NeedsReview") in group)
                    and query in Path(row["destination"]).name.casefold()}
        self.summary.configure(text=f"{len(self.rows)+len(self.extra_rows)} tâches · {sum(r['state'] in active for r in self.rows.values())+sum(r['state']=='running' for r in self.extra_rows.values())} actives")
        for key in self.tree.get_children():
            if key not in rows and key not in optional:
                self.tree.delete(key)
        for key, row in rows.items():
            progress = row.get("progress") or {}
            metric = row.get("metrics") or {}
            total = progress.get("total")
            percent = f"{min(100, int(progress['bytes']) * 100 / int(total)):.0f}%" if total and int(total) else "—"
            if row["state"] in ("Completed", "CompletedPreviously"):
                percent = "100%"
            values = (self.names.get(key, key.lstrip("0")), STATES.get(row["state"], row["state"]),
                      PRIORITIES.get(row["priority"], row["priority"]), percent,
                      human_bytes(progress.get("bytes", row.get("bytes"))),
                      human_bytes(metric["bytes_per_second"]) + "/s" if metric.get("bytes_per_second") is not None else "—",
                      human_eta(metric.get("remaining_seconds")))
            if self.tree.exists(key):
                self.tree.item(key, values=values)
            else:
                self.tree.insert("", "end", iid=key, values=values)
        for key, row in optional.items():
            state = row["state"]
            percent = "100%" if state == "completed" else "—"
            count = row["bytes"] if state == "completed" else None
            if state == "running" and row["id"] == self.extra.attempt:
                stage, done, total = self.extra.snapshot()
                if stage == "parts":
                    percent = f"{done}/{total} fragments"
                elif stage in ("receive", "assemble"):
                    count = done
            values = (f"{Path(row['destination']).name} · {row['kind'].upper()}",
                      "Interrompu" if state == "interrupted" else STATES.get(optional_states.get(state), "À vérifier"),
                      "—", percent, human_bytes(count), "—", "—")
            if self.tree.exists(key):
                self.tree.item(key, values=values)
            else:
                self.tree.insert("", "end", iid=key, values=values)
        if self.selected not in rows and self.selected not in optional:
            self.selected = None
        self.show_detail()
        self.controls()

    def show_detail(self):
        extra = self.extra_rows.get(self.selected)
        if extra:
            self.progress["value"] = 100 if extra["state"] == "completed" else 0
            self.detail.configure(text=f"{Path(extra['destination']).name} · {extra['kind'].upper()}")
            self.durable.configure(text="Historique local · revalidation de la source requise" if extra["state"] in RETRYABLE else "Transfert facultatif")
            return
        row = self.rows.get(self.selected, {})
        p = row.get("progress") or {}
        if not p:
            self.progress["value"] = 0
            self.detail.configure(text=STATES.get(row.get("state"), "Sélectionner un téléchargement."))
            self.durable.configure(text="Progression inconnue" if row else "")
            return
        total, done = p.get("total"), int(p["bytes"])
        self.progress["value"] = min(100, done * 100 / int(total)) if total and int(total) else 0
        self.detail.configure(text=f"{self.names.get(self.selected, self.selected)} · {human_bytes(done)} / {human_bytes(total)}")
        self.durable.configure(text=f"Sauvegardé : {human_bytes(p.get('durable_bytes'))} · tentative {p['attempt']}")

    def selection(self, _event=None):
        selected = self.tree.selection()
        self.selected = selected[0] if selected else None
        self.show_detail()
        self.controls()

    def controls(self):
        actions = self.rows.get(self.selected, {}).get("actions", {})
        enabled = self.fresh and not self.busy and not self.closing
        self.add.configure(state="normal" if enabled and self.catalog_keys else "disabled")
        key = self.catalog_keys[self.catalog.current()] if self.catalog.current() >= 0 else None
        self.revoke.configure(state="normal" if enabled and key and key not in self.rows else "disabled")
        self.new.configure(state="normal" if enabled else "disabled")
        self.private.configure(state="normal" if enabled else "disabled")
        self.extra_button.configure(state="normal" if not self.extra.active and not self.closing and not self.extra.journal_error else "disabled")
        self.extra_auth.configure(state="normal" if not self.extra.active and not self.closing and not self.extra.journal_error else "disabled")
        self.extra_history_button.configure(state="normal" if not self.closing and not self.extra.journal_error else "disabled")
        self.extra_cancel.configure(state="normal" if self.extra.active and not self.extra.cancel_event.is_set() else "disabled")
        self.browser.configure(state="normal" if enabled and self.browser_enabled else "disabled")
        extra = self.extra_rows.get(self.selected)
        for op, button in self.buttons.items():
            permitted = enabled and actions.get(op)
            if extra is not None:
                permitted = not self.closing and ((op == "resume" and extra["state"] in RETRYABLE
                             and not self.extra.active and not self.extra.journal_error)
                             or (op == "cancel" and self.extra.active and not self.extra.cancel_event.is_set() and extra["id"] == self.extra.attempt))
            button.configure(state="normal" if permitted else "disabled")
        self.priority.configure(state="readonly" if enabled and actions.get("reprioritize") else "disabled")

    def review_browser(self):
        self.review_scheduled = False
        if self.auto_browser_review.get():
            self.browser_download(automatic=True)

    def browser_download(self, automatic=False):
        if not self.browser_enabled or not self.fresh or self.busy or self.closing or getattr(self, "dialog_open", False):
            return
        self.dialog_open = True
        try:
            url = take_browser_proposal(self.inbox)
            if url is None:
                if not automatic:
                    messagebox.showinfo("Faylink", "Aucun lien proposé par le navigateur.", parent=self.root)
                return
            self.new_download(initial=url)
        except (OSError, ValueError):
            messagebox.showerror("Faylink", "Proposition illisible ou non autorisée.", parent=self.root)
        finally:
            self.dialog_open = False

    def new_download(self, initial=None, private=False):
        # Modal dialogs may process pending poll callbacks; never enqueue an
        # overlapping command. Pause polling until the dialog is dismissed.
        if self.busy or not self.fresh:
            return
        self.dialog_open = True
        try:
            url = simpledialog.askstring("Lien privé" if private else "Nouveau téléchargement",
                "Saisissez le lien HTTPS temporaire (masqué) :" if private else "Confirmez le lien HTTP(S) direct à télécharger :",
                parent=self.root, initialvalue=initial or "", **({"show": "*"} if private else {}))
            if not url:
                return
            destination = filedialog.asksaveasfilename(parent=self.root,
                title="Choisir un nouveau fichier de destination")
            if not destination:
                return
            session = private or "?" in url
            if session:
                validate_session_url(url)
                if not messagebox.askyesno("Lien temporaire", "Ce lien HTTPS ne sera pas enregistré. Pour reprendre après une pause ou un redémarrage, fournissez exactement le même lien avant son expiration. Continuer ?", parent=self.root):
                    return
            task = add_download(self.manifest, url, destination, self.workspace_root, session=session)
            self.names = catalog(self.manifest)
            self.session_keys = session_tasks(self.manifest)
            self.catalog_keys = list(self.names)
            self.catalog.configure(values=[f"{self.names[key]}  ·  {key.lstrip('0')}" for key in self.catalog_keys])
            self.catalog.current(self.catalog_keys.index(task))
            self.send({"op": "submit_session", "task": task, "source": url} if session else {"op": "submit", "task": task})
        except (OSError, ValueError):
            messagebox.showerror("Faylink", "Lien ou destination invalide, ou catalogue inaccessible.", parent=self.root)
        finally:
            self.dialog_open = False
            self.controls()

    def extra_download(self, retry=None, authenticated=False):
        if self.extra.active or self.closing or self.extra.journal_error or getattr(self, "dialog_open", False):
            return
        self.dialog_open = True
        try:
            authenticated = authenticated or (retry is not None and retry["kind"] == "https")
            url = simpledialog.askstring("HTTPS privé" if authenticated else "Média / FTP", "Lien HTTPS direct autorisé :" if authenticated else "Lien HLS (.m3u8), DASH (.mpd), FTP ou FTPS autorisé :", parent=self.root)
            if not url:
                return
            kind = "https" if authenticated else "ftp" if url.startswith(("ftp://", "ftps://")) else "dash" if url.lower().endswith(".mpd") else "hls"
            plain = url.startswith("ftp://")
            if plain and not messagebox.askyesno("FTP non chiffré", "FTP ne garantit ni confidentialité ni intégrité. Continuer ?", parent=self.root):
                return
            if retry is not None:
                if kind != retry["kind"]:
                    raise ValueError("protocol does not match original attempt")
                destination = retry["destination"]
            else:
                destination = filedialog.asksaveasfilename(parent=self.root, title="Nouveau fichier",
                                                           defaultextension=".ts" if kind == "hls" else ".mp4" if kind == "dash" else "")
            if not destination:
                return
            credentials = None
            if url.startswith("ftps://") and messagebox.askyesno("FTPS", "Le serveur exige-t-il une connexion authentifiée ? (identifiants non enregistrés)", parent=self.root):
                username = simpledialog.askstring("FTPS", "Identifiant :", parent=self.root, show="*")
                if username is None:
                    return
                password = simpledialog.askstring("FTPS", "Mot de passe :", parent=self.root, show="*")
                if password is None:
                    return
                credentials = (username, password)
            bearer = None
            if authenticated:
                bearer = simpledialog.askstring("HTTPS privé", "Jeton Bearer (non enregistré) :", parent=self.root, show="*")
                if bearer is None:
                    return
            digest_file = None
            if kind in ("hls", "dash") and messagebox.askyesno("Reprise vérifiée", "Activer la reprise avec une liste SHA-256 fiable, fournie par la source ? Les fragments seront conservés dans un dossier local.", parent=self.root):
                digest_file = filedialog.askopenfilename(parent=self.root, title="Liste SHA-256 (un par fragment, dans l’ordre)")
                if not digest_file:
                    return
            self.extra.start(kind, url, destination, allow_plaintext=plain, credentials=credentials, digest_file=digest_file, bearer=bearer)
            self.extra_status.configure(text="Média / FTP : transfert en cours (file indépendante)")
        except (OSError, ValueError):
            messagebox.showerror("Faylink", "Lien ou destination non pris en charge.", parent=self.root)
        finally:
            self.dialog_open = False
            self.controls()

    def extra_history(self):
        if self.closing or getattr(self, "dialog_open", False):
            return
        try:
            rows = self.extra.history()
        except ValueError:
            messagebox.showerror("Historique", "Historique local indisponible.", parent=self.root)
            self.controls()
            return
        window = tk.Toplevel(self.root)
        window.title("Historique Média / FTP")
        window.geometry("680x360")
        window.transient(self.root)
        window.grab_set()
        self.dialog_open = True
        table = ttk.Treeview(window, columns=("file", "protocol", "state", "bytes"), show="headings", selectmode="browse")
        for key, label, width in (("file", "Fichier", 280), ("protocol", "Protocole", 90), ("state", "État", 130), ("bytes", "Octets", 100)):
            table.heading(key, text=label)
            table.column(key, width=width)
        table.pack(fill="both", expand=True, padx=12, pady=12)
        states = {"running": "En cours", "completed": "Terminé", "failed": "Échec", "cancelled": "Annulé", "interrupted": "Interrompu"}
        for row in rows:
            table.insert("", "end", iid=str(row["id"]), values=(Path(row["destination"]).name, row["kind"].upper(), states.get(row["state"], "À vérifier"), human_bytes(row["bytes"])))
        def dismiss():
            self.dialog_open = False
            window.destroy()
        def retry():
            selected = table.selection()
            row = next((item for item in rows if selected and str(item["id"]) == selected[0]), None)
            if row is None or row["state"] not in RETRYABLE or self.extra.active:
                return
            dismiss()
            self.extra_download(retry=row)
        ttk.Button(window, text="Relancer / reprendre", command=retry).pack(side="left", padx=12, pady=(0, 12))
        ttk.Button(window, text="Fermer", command=dismiss).pack(side="right", padx=12, pady=(0, 12))
        window.protocol("WM_DELETE_WINDOW", dismiss)

    def cancel_extra(self):
        self.extra.cancel()
        self.extra_status.configure(text="Média / FTP : annulation demandée…")
        self.controls()

    def revoke_link(self):
        index = self.catalog.current()
        if index < 0 or not self.fresh or self.busy or self.closing:
            return
        task = self.catalog_keys[index]
        if task in self.rows:
            return
        self.dialog_open = True
        try:
            if not messagebox.askyesno("Oublier le lien", "Retirer cette autorisation locale ? Les fichiers ne seront pas supprimés.", parent=self.root):
                return
            if not self.fresh or self.busy or self.closing or task in self.rows:
                return
            if revoke_download(self.manifest, task):
                self.names = catalog(self.manifest)
                self.session_keys = session_tasks(self.manifest)
                self.catalog_keys = list(self.names)
                self.catalog.configure(values=[f"{self.names[key]}  ·  {key.lstrip('0')}" for key in self.catalog_keys])
                if self.catalog_keys:
                    self.catalog.current(0)
                else:
                    self.catalog.set("")
                self.status.configure(text="Lien retiré. Aucun fichier supprimé.")
        except (OSError, ValueError):
            messagebox.showerror("Faylink", "Impossible de retirer cette autorisation.", parent=self.root)
        finally:
            self.dialog_open = False
            self.controls()

    def session_command(self, task, op):
        if not self.fresh or self.busy or self.closing:
            return
        self.dialog_open = True
        try:
            source = simpledialog.askstring("Lien temporaire", "Saisissez à nouveau le lien HTTPS exact :", parent=self.root, show="*")
            if not source:
                return
            validate_session_url(source)
            self.send({"op": op, "task": task, "source": source})
        except ValueError:
            messagebox.showerror("Faylink", "Lien HTTPS temporaire invalide.", parent=self.root)
        finally:
            self.dialog_open = False
            self.controls()

    def submit(self):
        index = self.catalog.current()
        if index >= 0:
            task = self.catalog_keys[index]
            if task in self.session_keys:
                self.session_command(task, "submit_session")
            else:
                self.send({"op": "submit", "task": task})

    def action(self, op):
        extra = self.extra_rows.get(self.selected)
        if extra is not None:
            if op == "cancel" and self.extra.active and extra["id"] == self.extra.attempt:
                self.cancel_extra()
            elif op == "resume" and extra["state"] in RETRYABLE and not self.extra.active:
                self.extra_download(retry=extra)
            return
        if self.selected in self.rows:
            if op == "resume" and self.selected in self.session_keys:
                self.session_command(self.selected, "resume_session")
            else:
                self.send({"op": op, "task": self.selected})

    def set_priority(self, _event=None):
        if self.selected in self.rows and self.priority.current() >= 0:
            self.send({"op": "reprioritize", "task": self.selected,
                       "priority": ("low", "normal", "high")[self.priority.current()]})

    def close(self):
        self.closing = True
        self.controls()
        self.status.configure(text="Arrêt du moteur…")
        if self.extra.active:
            self.cancel_extra()

    def force_close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.extra.close()
        self.root.destroy()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    frozen = getattr(sys, "frozen", False)
    folder = Path(sys.executable).resolve().parent if frozen else None
    suffix = ".exe" if os.name == "nt" else ""
    parser.add_argument("--bridge", default=folder / f"faylink-desktop-bridge{suffix}" if frozen else None, required=not frozen)
    parser.add_argument("--engine", default=folder / f"faylink{suffix}" if frozen else None, required=not frozen)
    parser.add_argument("--check-startup", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--queue-state", type=Path, default=Path.home() / ".faylink" / "queue")
    parser.add_argument("--max-tasks", type=int, default=4)
    args = parser.parse_args()
    if args.check_startup and (args.manifest is None or args.queue_state == Path.home() / ".faylink" / "queue"):
        parser.error("startup check requires an isolated manifest and queue directory")
    root = tk.Tk()
    if args.check_startup:
        root.withdraw()
    try:
        if args.manifest is None:
            data = args.queue_state.parent
            data.mkdir(mode=0o700, parents=True, exist_ok=True)
            args.manifest = data / "authorized.tsv"
            try:
                with args.manifest.open("x", encoding="utf-8"):
                    pass
            except FileExistsError:
                pass
        app = Desktop(root, args)
    except (OSError, ValueError):
        if not args.check_startup:
            messagebox.showerror("Faylink", "Impossible d’ouvrir le moteur ou le manifeste autorisé.")
        root.destroy()
        return 1
    confirmed = False
    if args.check_startup:
        deadline = time.monotonic() + 20

        def check():
            nonlocal confirmed
            if app.fresh and not app.busy:
                confirmed = True
                app.close()
            elif app.process.poll() is not None or time.monotonic() >= deadline:
                app.force_close()
            else:
                root.after(80, check)

        root.after(80, check)
    root.mainloop()
    return 0 if not args.check_startup or (confirmed and app.process.returncode == 0) else 1


if __name__ == "__main__":
    raise SystemExit(main())
