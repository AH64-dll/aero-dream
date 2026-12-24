"""Aero Dream room editor. All gameplay, replay and rendering are supplied by aero-lab."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import tkinter as tk
from tkinter import filedialog, messagebox, simpledialog, ttk

BG, PANEL, FIELD, LINE = "#0e141e", "#161f2c", "#202e3e", "#2a3a4c"
FG, SUB, MINT, GOLD, RED = "#e9f1fa", "#a0b3c8", "#6bdfc7", "#ffca7b", "#ff8e89"
FONT = "DejaVu Sans"
EDITABLE = {"valve", "toy", "beacon", "memory"}
RULES = {
    "Slam warning": "slam_warn_tick", "Slam impact": "slam_impact_tick",
    "Regroup time": "gather_ticks", "Retry delay": "retry_delay_ticks",
    "Use radius": "use_radius_mm", "Gravity": "gravity_per_tick",
    "Hit start": "hit_begin", "Hit end": "hit_end", "Recovery": "recovery"
}


class Lab:
    def __init__(self, binary, folder, inputs=None, rules=None):
        self.folder = Path(folder).resolve()
        self.folder.mkdir(parents=True, exist_ok=True)
        args = [binary, "--project", self.folder]
        if inputs:
            args.append(inputs)
        if rules:
            if not inputs:
                raise ValueError("Supply an input route with custom rules")
            args.append(rules)
        self.args = args
        self.process = subprocess.Popen(args, text=True, stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            self.info = self.ask("help")
        except Exception:
            self.close()
            raise

    def ask(self, op, **values):
        p = self.process
        try:
            print(json.dumps(dict(op=op, **values), ensure_ascii=False, separators=(",", ":"), allow_nan=False), file=p.stdin, flush=True)
            line = p.stdout.readline()
        except BrokenPipeError:
            line = ""
        if not line:
            raise RuntimeError(p.stderr.read().strip() or "The editor process stopped")
        reply = json.loads(line)
        if not reply["ok"]:
            raise ValueError(reply["error"])
        self.rev = reply["revision"]
        return reply["result"]

    def close(self):
        if not self.process.stdin.closed:
            try:
                self.process.stdin.close()
            except BrokenPipeError:
                pass
        try:
            self.process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            self.process.wait()
        self.process.stdout.close()
        self.process.stderr.close()


def frame(parent, bg=PANEL, **kw):
    return tk.Frame(parent, bg=bg, **kw)


def label(parent, text, color=FG, size=10, bold=False, **kw):
    return tk.Label(parent, text=text, font=(FONT, size, "bold" if bold else "normal"),
                    fg=color, bg=parent["bg"], anchor="w", **kw)


def button(parent, title, fn, accent=False):
    return tk.Button(parent, text=title, command=fn, bg=MINT if accent else FIELD,
                     fg=BG if accent else FG, activebackground="#3b566a", activeforeground=FG,
                     disabledforeground="#66778a", font=(FONT, 9, "bold"), bd=0,
                     highlightthickness=0, padx=11, pady=7, cursor="hand2")


def heading(parent, text):
    label(parent, text, SUB, 9, True).pack(fill="x", pady=(14, 7))


def entry(parent, variable):
    return tk.Entry(parent, textvariable=variable, bg=FIELD, fg=FG,
                    highlightcolor=MINT, highlightthickness=1, highlightbackground=LINE,
                    insertbackground=FG, bd=5, relief="flat", width=8, font=(FONT, 10))


class Studio:
    def __init__(self, root, args):
        self.root, self.args = root, args
        self.lab = Lab(args.binary, args.project, args.input, args.rules)
        self.root.title("Aero Dream Studio")
        self.root.configure(bg=BG)
        self.root.geometry("1190x770")
        self.root.minsize(1000, 690)
        self.root.protocol("WM_DELETE_WINDOW", self.close)
        self.root.report_callback_exception = self.error
        self.selected = None
        self.scene = None
        self.drag = None
        self.mode = "Map"
        self.timer = None
        self.player = None
        self.tick = min(560, self.lab.info["ticks"])
        self.x, self.z = tk.StringVar(), tk.StringVar()
        self.grid = tk.StringVar(value="100")
        self.rule = tk.StringVar(value="Slam warning")
        self.value = tk.StringVar()
        self.protect = tk.BooleanVar(value=True)
        self.mark = tk.StringVar()
        self.create_widgets()
        self.refresh()
        self.notice("Drag a target on the map, or select it and edit its coordinates.")
        self.root.bind("<Control-z>", lambda e: self.history("undo"))
        self.root.bind("<Control-y>", lambda e: self.history("redo"))

    def error(self, kind, exc, tb):
        self.notice(str(exc), RED)
        if self.scene and self.mode == "Map":
            self.draw()

    def notice(self, text, color=MINT):
        self.status.config(text=text, fg=color)

    def close(self):
        if self.player and self.player.poll() is None:
            self.notice("Exit the playtest with Escape before closing Studio.", GOLD)
            return
        self.lab.close()
        self.root.destroy()

    def create_widgets(self):
        style = ttk.Style()
        style.theme_use("clam")
        style.configure("TCombobox", padding=5, foreground=FG, background=FIELD,
                        bordercolor=LINE, arrowcolor=FG)
        style.map("TCombobox", fieldbackground=[("readonly", FIELD)],
                  selectbackground=[("readonly", FIELD)], selectforeground=[("readonly", FG)])
        top = frame(self.root)
        top.pack(fill="x", pady=(0, 2))
        label(top, "AERO", MINT, 16, True).pack(side="left", padx=(18, 5), pady=13)
        label(top, "DREAM STUDIO", FG, 12, True).pack(side="left", padx=(0, 22))
        self.project = label(top, "", SUB)
        self.project.pack(side="left")
        for text, fn in [("Verify route", self.verify), ("Export rules", self.export),
                         ("Open project", self.open), ("Reload", self.reload)]:
            button(top, text, fn, text == "Verify route").pack(side="right", padx=5)
        self.status = label(self.root, "", MINT, 10)
        self.status.pack(side="bottom", fill="x", padx=16, pady=9)
        timeline = frame(self.root)
        timeline.pack(side="bottom", fill="x", pady=(2, 0))
        self.readout = label(timeline, "", FG, 11, True, width=14)
        self.readout.pack(side="left", padx=14)
        button(timeline, "-1", lambda: self.seek(self.tick - 1)).pack(side="left")
        button(timeline, "+1", lambda: self.seek(self.tick + 1)).pack(side="right", padx=12)
        self.scale = tk.Scale(timeline, from_=0, to=self.lab.info["ticks"],
                              orient="horizontal", showvalue=False, sliderlength=16,
                              bg=MINT, troughcolor=FIELD, bd=0, highlightthickness=0,
                              activebackground=FG, command=self.scrub)
        self.scale.pack(fill="x", expand=True, padx=12, pady=18)
        side = frame(self.root, width=205)
        side.pack(side="left", fill="y")
        side.pack_propagate(False)
        left = frame(side)
        left.pack(fill="both", expand=True, padx=14)
        heading(left, "ROOMS")
        self.rooms = frame(left)
        self.rooms.pack(fill="x")
        heading(left, "OBJECTS")
        self.objects = tk.Listbox(left, bg=PANEL, fg=FG, selectbackground="#294654",
                                  selectforeground=MINT, bd=0, highlightthickness=0,
                                  activestyle="none", exportselection=False,
                                  font=(FONT, 11), height=6)
        self.objects.pack(fill="both", expand=True)
        self.objects.bind("<<ListboxSelect>>", self.pick)
        heading(left, "BOOKMARKS")
        self.marks = ttk.Combobox(left, textvariable=self.mark, state="readonly", width=16)
        self.marks.pack(fill="x")
        self.marks.bind("<<ComboboxSelected>>", lambda e: self.seek(self.bookmarks[self.mark.get()]))
        row = frame(left)
        row.pack(fill="x", pady=8)
        button(row, "Add", self.bookmark).pack(side="left")
        button(row, "Remove", self.remove_mark).pack(side="right")
        box = frame(self.root, width=254)
        box.pack(side="right", fill="y")
        box.pack_propagate(False)
        right = frame(box)
        right.pack(fill="both", expand=True, padx=15)
        heading(right, "INSPECTOR")
        self.title = label(right, "", FG, 13, True)
        self.title.pack(fill="x")
        self.details = label(right, "", SUB, 9, justify="left", height=3)
        self.details.pack(fill="x", pady=4)
        row = frame(right)
        row.pack(fill="x")
        self.entries = []
        for text, var in [("X  mm", self.x), ("Z  mm", self.z)]:
            col = frame(row)
            col.pack(side="left", fill="x", expand=True, padx=(0, 6))
            label(col, text, SUB, 9).pack(fill="x")
            field = entry(col, var)
            field.pack(fill="x", pady=3)
            self.entries.append(field)
        row = frame(right)
        row.pack(fill="x", pady=6)
        label(row, "Snap (mm)", SUB).pack(side="left")
        ttk.Combobox(row, textvariable=self.grid, state="readonly", width=7,
                     values=("1", "25", "50", "100", "250", "500")).pack(side="right")
        self.move_btn = button(right, "Check placement", self.move, True)
        self.move_btn.pack(fill="x", pady=4)
        heading(right, "SIMULATION RULE")
        rules = ttk.Combobox(right, textvariable=self.rule, state="readonly", values=list(RULES))
        rules.pack(fill="x")
        rules.bind("<<ComboboxSelected>>", lambda e: self.rule_value())
        row = frame(right)
        row.pack(fill="x", pady=7)
        entry(row, self.value).pack(side="left", fill="x", expand=True)
        button(row, "Check rule", self.change_rule).pack(side="right", padx=(6, 0))
        self.unit = label(right, "", SUB, 9)
        self.unit.pack(fill="x")
        tk.Checkbutton(right, text="Require one stamp", variable=self.protect,
                       bg=PANEL, fg=FG, activebackground=PANEL, activeforeground=FG,
                       selectcolor=FIELD, font=(FONT, 10), anchor="w").pack(fill="x", pady=(10, 0))
        heading(right, "DEPENDENCIES")
        self.deps_label = label(right, "Source: rooms.csv", SUB, 9, wraplength=215, justify="left")
        self.deps_label.pack(fill="x", pady=(0, 6))
        heading(right, "ROUTE EVENTS")
        self.events = tk.Listbox(right, bg=PANEL, fg=SUB, bd=0, highlightthickness=0,
                                 selectbackground=FIELD, selectforeground=MINT,
                                 font=(FONT, 9), height=5, exportselection=False)
        self.events.pack(fill="both", expand=True, pady=(0, 8))
        self.events.bind("<<ListboxSelect>>", self.event_jump)
        center = frame(self.root, BG)
        center.pack(fill="both", expand=True, padx=12)
        toolbar = frame(center, BG)
        toolbar.pack(fill="x", pady=10)
        self.views = {}
        for text in ("Map", "Camera", "Compare"):
            btn = button(toolbar, text, lambda t=text: self.view(t))
            self.views[text] = btn
            btn.pack(side="left", padx=(0, 5))
        self.play_btn = button(toolbar, "Play here", self.play, True)
        self.play_btn.pack(side="right", padx=(8, 0))
        self.redo = button(toolbar, "Redo", lambda: self.history("redo"))
        self.undo = button(toolbar, "Undo", lambda: self.history("undo"))
        for btn in (self.redo, self.undo):
            btn.pack(side="right", padx=(4, 0))
        self.area = label(center, "", FG, 12, True)
        self.area.pack(fill="x", pady=4)
        self.canvas = tk.Canvas(center, bg="#101b28", bd=0, highlightthickness=0)
        self.canvas.pack(fill="both", expand=True, pady=7)
        self.canvas.bind("<Configure>", lambda e: self.draw())
        self.canvas.bind("<Button-1>", self.down)
        self.canvas.bind("<B1-Motion>", self.motion)
        self.canvas.bind("<ButtonRelease-1>", self.up)
        self.legend = label(center, "", SUB, 9)
        self.legend.pack(fill="x", pady=(0, 8))

    def play(self):
        if self.player is not None:
            return
        args = self.lab.args
        self.play_log = tempfile.TemporaryFile(mode="w+t")
        self.player = subprocess.Popen([args[0], "--playtest", str(self.lab.rev), str(self.tick),
                                        *args[1:]], stderr=self.play_log, stdin=subprocess.DEVNULL)
        self.play_btn.config(state="disabled")
        self.notice(f"Playing revision {self.lab.rev} from tick {self.tick}. Escape returns to Studio.")
        self.root.after(200, self.check_player)

    def check_player(self):
        if self.player.poll() is None:
            self.root.after(200, self.check_player)
            return
        self.play_log.seek(0)
        if self.player.returncode:
            self.notice((self.play_log.read().strip() or "Playtest stopped").splitlines()[-1], RED)
        else:
            self.notice("Playtest finished. Your project and saved game are unchanged.")
        self.play_log.close()
        self.player = None
        self.play_btn.config(state="normal")

    def open(self):
        folder = filedialog.askdirectory(title="Choose a project or an empty directory")
        if folder:
            self.reload(folder)

    def reload(self, folder=None):
        new = Lab(self.args.binary, folder or self.lab.folder, self.args.input, self.args.rules)
        self.lab.close()
        self.lab = new
        self.selected = None
        self.mode = "Map"
        self.refresh()
        self.notice(f"Opened {self.lab.folder}")

    def export(self):
        path = filedialog.asksaveasfilename(title="Export new rules file", defaultextension=".json",
                                           initialfile=f"rules-r{self.lab.rev}.json", confirmoverwrite=False)
        if path:
            with open(path, "x", encoding="utf8") as f:
                json.dump(self.lab.ask("rules"), f, indent=2)
            self.notice(f"Rules written to {path}")

    def bookmark(self):
        name = simpledialog.askstring("Bookmark", "Name for the current camera tick", parent=self.root)
        if name and name.strip():
            self.lab.ask("bookmark", base=self.lab.rev, name=name.strip(), at=self.tick)
            self.mark.set(name.strip())
            self.refresh()

    def remove_mark(self):
        if self.mark.get():
            self.lab.ask("bookmark", base=self.lab.rev, name=self.mark.get(), at=None)
            self.mark.set("")
            self.refresh()

    def refresh(self):
        self.info = self.lab.ask("help")
        self.rules = self.lab.ask("rules")
        self.rule_value()
        self.project.config(text=f"{self.lab.folder.name[:22]}   /   r{self.lab.rev}")
        self.undo.config(state="normal" if self.info["undo"] else "disabled")
        self.redo.config(state="normal" if self.info["redo"] else "disabled")
        self.views["Compare"].config(state=self.undo["state"])
        if self.mode == "Compare" and not self.info["undo"]:
            self.mode = "Map"
        self.bookmarks = self.lab.ask("bookmarks")
        self.marks.config(values=list(self.bookmarks))
        if self.mark.get() not in self.bookmarks:
            self.mark.set(next(iter(self.bookmarks), ""))
        self.rows = []
        start = 0
        while start is not None and len(self.rows) < 5000:
            page = self.lab.ask("events", **{"from": start})
            self.rows.extend(page["rows"])
            start = page["next"]
        self.events.delete(0, "end")
        for event in self.rows:
            self.events.insert("end", f'{event["tick"]:04}   {event["kind"]}   {event["subject"]}')
        for w in self.rooms.winfo_children():
            w.destroy()
        rooms = {self.lab.ask("scene", at=0)["state"]["area"]: 0}
        for e in self.rows:
            if e["kind"] == "enter":
                rooms.setdefault(e["subject"], e["tick"])
        self.room_buttons = {}
        for i, (name, at) in enumerate(rooms.items(), 1):
            b = button(self.rooms, f'{i:02}   {name.replace("-", " ").title()}', lambda t=at: self.seek(t))
            self.room_buttons[name] = b
            b.config(anchor="w", pady=5)
            b.pack(fill="x", pady=1)
        self.seek(self.tick)

    def rule_value(self):
        key = RULES[self.rule.get()]
        self.value.set(self.rules[key])
        self.unit.config(text="Millimetres" if key.endswith("_mm") else
                         "Millimetres per tick squared" if key=="gravity_per_tick" else "Ticks at 60 Hz")

    def event_jump(self, _):
        selected = self.events.curselection()
        if selected:
            self.seek(self.rows[selected[0]]["tick"])

    def pick(self, _):
        selected = self.objects.curselection()
        if selected:
            self.select(self.items[selected[0]]["id"])
            self.draw()

    def select(self, name):
        self.selected = name
        self.drag = None
        self.objects.selection_clear(0, "end")
        index = next((i for i, o in enumerate(self.items) if o["id"] == name), None)
        o = None if index is None else self.items[index]
        if o:
            self.objects.selection_set(index)
            self.objects.see(index)
        editable = o and o["kind"] in EDITABLE
        self.title.config(text=name or "No object")
        self.x.set(o["center"][0] if o else "")
        self.z.set(o["center"][2] if o else "")
        self.details.config(text=self.describe(o) if o else "")
        if o:
            try:
                info = self.lab.ask("deps", id=name)
                rows = info.get("objects") or []
                if rows:
                    r = rows[0]
                    up = ", ".join(r["depends_on"]) or "none"
                    down = ", ".join(r["affects"]) or "none"
                    self.deps_label.config(text=f'Src: rooms.csv\nNeeds: {up}\nAffects: {down}')
            except Exception:
                self.deps_label.config(text="Src: rooms.csv")
        for w in [*self.entries, self.move_btn]:
            w.config(state="normal" if editable else "disabled")

    def describe(self, o):
        x, y, z = o["half"]
        link = {"toy":"Tune / 1400 mm / five-toy mask", "valve":"Interact / drain sequence",
                "memory":"Interact / tuner unlock", "beacon":"Interact / light sequence"}.get(o["kind"], "Fixed geometry")
        return f'{o["kind"].upper()}   /   {"SOLID" if o["solid"] else "NON-SOLID"}\nBounds   {2*x} x {2*y} x {2*z} mm\n{link}'

    def scrub(self, value):
        if int(value) != self.tick:
            if self.timer:
                self.root.after_cancel(self.timer)
            self.timer = self.root.after(90, self.seek, int(value))

    def seek(self, at):
        if self.timer:
            self.root.after_cancel(self.timer)
            self.timer = None
        self.tick = max(0, min(at, self.info["ticks"]))
        self.scale.set(self.tick)
        self.readout.config(text=f'{self.tick:04} / {self.info["ticks"]}')
        self.scene = self.lab.ask("scene", at=self.tick)
        state = self.scene["state"]
        self.area.config(text=f'{state["area"].replace("-", " ").title()}     /     {state["actor"]}     /     {self.tick/60:.2f} s')
        for name, btn in self.room_buttons.items():
            current = name == state["area"]
            btn.config(bg="#294654" if current else FIELD, fg=MINT if current else FG)
        self.items = self.scene["objects_mm"]
        self.objects.delete(0, "end")
        for o in self.items:
            self.objects.insert("end", o["id"])
        ids = [o["id"] for o in self.items]
        self.select(self.selected if self.selected in ids else next(iter(ids), None))
        self.view(self.mode)

    def view(self, mode):
        self.mode = mode
        for key, b in self.views.items():
            b.config(bg=MINT if key == mode else FIELD, fg=BG if key == mode else FG)
        self.canvas.delete("all")
        self.images = []
        if mode != "Map":
            self.notice("Rendering from the replay camera...", GOLD)
            self.root.update_idletasks()
            for before in ([True, False] if mode == "Compare" else [False]):
                result = self.lab.ask("frame", at=self.tick, pixels=True, before=before)
                if result["tick"] != self.tick or result["project_revision"] != self.lab.rev:
                    raise ValueError("Stale preview")
                img = tk.PhotoImage(data=bytes.fromhex(result["ppm_hex"]), format="PPM")
                self.images.append(img)
            self.notice(f'Camera tick {self.tick}    /    {result["driver"]}')
        self.draw()

    def draw(self):
        if not self.scene:
            return
        c = self.canvas
        c.delete("all")
        w, h = c.winfo_width(), c.winfo_height()
        if w < 30 or h < 30:
            return
        if self.mode != "Map":
            self.scaled = []
            n = len(self.images)
            for i, image in enumerate(self.images):
                factor = max(1, math.ceil(640/w), math.ceil(360/(h/n-20))) if h/n>20 else 4
                img = image.subsample(factor)
                self.scaled.append(img)
                y = (i+.5)*h/n
                c.create_image(w/2, y+10, image=img)
                c.create_text(w/2, y-img.height()/2-4, text="PREVIOUS" if n==2 and i==0 else "CURRENT",
                              fill=MINT, font=(FONT, 9, "bold"))
            self.legend.config(text="Player camera   /   Rendered by Aero Dream   /   640 x 360 source")
            return
        self.legend.config(text="Gold   player    /    Mint   selection    /    Dashed   range    /    Grid   1 m")
        self.ratio = min((w-62)/7600, (h-62)/6500)
        self.origin = (w/2, h/2+2750*self.ratio)
        for x in range(-3000, 3001, 1000):
            c.create_line(*self.xy(x,-6000), *self.xy(x,500), fill=LINE)
        for z in range(-6000, 1, 1000):
            c.create_line(*self.xy(-3800,z), *self.xy(3800,z), fill=LINE)
        c.create_rectangle(*self.xy(-3800,-6000), *self.xy(3800,500), outline="#3b5269")
        s = self.scene["state"]
        x, z = self.xy(s["x_mm"], s["z_mm"])
        fx, fz = [(0,-1),(1,0),(0,1),(-1,0)][s["facing"]]
        c.create_line(x,z,x+fx*27,z+fz*27,fill=GOLD,width=2,arrow="last")
        c.create_oval(x-6,z-6,x+6,z+6,fill=GOLD,outline=BG)
        if s["area"]=="lullaby" and s["actor"]=="Scientist" and not s["open"]:
            # Front-facing 350 mm half-width aim corridor, clipped at the
            # same 1.4 m circle as the authored tune interaction.
            points = []
            for side in (-350,350):
                points.append((x-fz*side*self.ratio, z+fx*side*self.ratio))
            for side in range(350,-351,-25):
                ahead=math.sqrt(1400**2-side**2)
                points.append((x+(fx*ahead-fz*side)*self.ratio,z+(fz*ahead+fx*side)*self.ratio))
            c.create_polygon(points,fill="",outline=GOLD,dash=(2,3))
        for o in self.items:
            if o["id"] == self.selected and o["kind"] in EDITABLE:
                cx, cz = self.xy(o["center"][0],o["center"][2])
                r = (1400 if o["kind"]=="toy" else self.rules["use_radius_mm"])*self.ratio
                c.create_oval(cx-r,cz-r,cx+r,cz+r,outline="#4cb2ac",dash=(4,5))
        for o in self.items:
            x, z = self.xy(o["center"][0], o["center"][2])
            rx, rz = max(6,o["half"][0]*self.ratio),max(6,o["half"][2]*self.ratio)
            color = "#%02x%02x%02x" % tuple(o["tint_rgb"])
            if o["active"] and o["kind"]=="toy":
                color={"bell":"#f1a741","kite":"#ed5e76","top":"#47c0b7",
                       "moon":"#ffdb7b","doll":"#a873cf"}.get(o["id"],color)
            selected = o["id"]==self.selected
            shape = c.create_oval if o["kind"] in EDITABLE else c.create_rectangle
            shape(x-rx,z-rz,x+rx,z+rz,fill=color,outline=MINT if selected else "#7389a0",width=3 if selected else 1)
            c.create_text(x,z-rz-12,text=o["id"],fill=MINT if selected else FG,font=(FONT,9,"bold"))
        if self.drag:
            x,z = self.drag
            c.create_oval(x-10,z-10,x+10,z+10,outline=MINT,width=2)
            c.create_line(*self.anchor,x,z,fill=MINT,dash=(3,4))

    def xy(self, x, z):
        return self.origin[0]+x*self.ratio,self.origin[1]+z*self.ratio

    def down(self, e):
        if self.mode!="Map":
            return
        for o in self.items:
            x,z = self.xy(o["center"][0],o["center"][2])
            if abs(x-e.x)<=max(13,o["half"][0]*self.ratio) and abs(z-e.y)<=max(13,o["half"][2]*self.ratio):
                self.select(o["id"])
                if o["kind"] in EDITABLE:
                    self.anchor = x,z
                    self.drag = self.anchor
                self.draw()
                break

    def motion(self,e):
        if self.drag:
            grid = int(self.grid.get())
            x,z = [round((v-o)/self.ratio/grid)*grid for v,o in zip((e.x,e.y),self.origin)]
            self.x.set(x)
            self.z.set(z)
            self.drag = self.xy(x,z)
            self.draw()

    def up(self,e):
        if self.drag:
            moved = self.drag != self.anchor
            self.drag = None
            self.draw()
            if moved:
                self.move()

    def move(self):
        if self.selected:
            self.trial(moves=[dict(id=self.selected, x_mm=int(self.x.get()),
                                   z_mm=int(self.z.get()), snap_mm=int(self.grid.get()))])

    def change_rule(self):
        self.trial(set=[dict(field=RULES[self.rule.get()],value=int(self.value.get()))])

    def trial(self, **edit):
        checks=[dict(kind="stamp",count=1)] if self.protect.get() else []
        fields = dict(base=self.lab.rev,checks=checks,**edit)
        receipt = self.lab.ask("trial", **fields)
        changes = receipt["event_count_delta"]
        summary = ", ".join(f"{k} {v:+}" for k,v in changes.items()) or "Event counts unchanged"
        diff = receipt["first_difference"]
        before,after = diff["before"],diff["after"]
        def describe(ev):
            return f'{ev["tick"]}   {ev["kind"]}   {ev["subject"]}' if ev else "None"
        aff = ", ".join(receipt.get("affected_objects") or []) or "none"
        msg = f'{summary}\nAffected: {aff}\n\nFirst difference\nBefore   {describe(before)}\nAfter     {describe(after)}'
        if not messagebox.askokcancel("Apply this revision?",msg,parent=self.root):
            self.seek(self.tick)
            self.rule_value()
            self.notice("Draft canceled. Project unchanged.", SUB)
            return
        self.lab.ask("trial",commit=True,**fields)
        self.refresh()
        self.notice(f"Saved revision {self.lab.rev}    /    {summary}")

    def history(self, op):
        self.lab.ask(op, base=self.lab.rev)
        self.refresh()
        self.notice(f"{op.title()} saved as revision {self.lab.rev}")

    def verify(self):
        result=self.lab.ask("verify", checks=[dict(kind="stamp",count=1),dict(kind="open",count=3)])
        self.notice(f'Replay matched    /    {result["final"]["tick"]} ticks    /    Three openings    /    One stamp')



# Standalone scene mode uses a separate local protocol. No game, route or rules are loaded.
SCENE_LIMIT = 256 * 1024

def scene_json(raw):
    def exact(pairs):
        value = {}
        for k, v in pairs:
            if k in value:
                raise ValueError(f"Duplicate JSON field: {k}")
            value[k] = v
        return value
    def finite(token):
        raise ValueError(f"Invalid number: {token}")
    return json.loads(raw, object_pairs_hook=exact, parse_constant=finite)


class SceneStudio:
    def __init__(self, root, args):
        self.root = root
        folder = args.scene.resolve()
        folder.mkdir(parents=True, exist_ok=True)
        cmd = [args.binary, "--scene", folder]
        if args.catalog:
            cmd.extend(["--catalog", args.catalog.resolve()])
        self.client = Lab.__new__(Lab)
        self.client.process = subprocess.Popen(cmd, text=True, encoding="utf-8", stdin=subprocess.PIPE,
                                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            state = self.client.ask("info")
            self.catalog = self.client.ask("catalog")
            self.layout(folder)
            self.install(state)
            self.saved_signature = self.signature(self.document)
        except Exception:
            self.client.close()
            raise
        self.root.protocol("WM_DELETE_WINDOW", self.close)

    def layout(self, folder):
        root = self.root
        root.title("Aero Dream Studio  |  Scene workshop")
        root.geometry("1180x710")
        root.columnconfigure(0, weight=1)
        root.rowconfigure(2, weight=1)
        top = ttk.Frame(root, padding=(14, 12))
        top.grid(row=0, column=0, sticky="ew")
        ttk.Label(top, text="SCENE WORKSHOP", font=(FONT, 16, "bold")).pack(side="left")
        ttk.Label(top, text=str(folder)).pack(side="right")
        bar = ttk.Frame(root, padding=(14, 0, 14, 8))
        bar.grid(row=1, column=0, sticky="ew")
        for name, op in (("Blank", self.blank), ("Open JSON…", self.open), ("Apply edit", self.apply),
                         ("Undo", self.undo), ("Save generation", self.save),
                         ("Add object", self.add_object), ("Import motion…", self.motion)):
            ttk.Button(bar, text=name, command=lambda f=op: self.guard(f)).pack(side="left", padx=2)
        pane = ttk.Panedwindow(root, orient="horizontal")
        pane.grid(row=2, column=0, sticky="nsew", padx=14)
        left = ttk.Frame(pane)
        left.rowconfigure(1, weight=1)
        left.columnconfigure(0, weight=1)
        ttk.Label(left, text="Scene document  /  Edit JSON or add an object").grid(row=0, column=0, sticky="w")
        self.text = tk.Text(left, bg=FIELD, fg=FG, insertbackground=MINT, wrap="none", undo=False)
        self.text.grid(row=1, column=0, sticky="nsew")
        sb = ttk.Scrollbar(left, command=self.text.yview)
        sb.grid(row=1, column=1, sticky="ns")
        self.text.configure(yscrollcommand=sb.set)
        pane.add(left, weight=1)
        right = ttk.Frame(pane, padding=(12, 0))
        pane.add(right, weight=2)
        controls = ttk.Frame(right)
        controls.pack(fill="x")
        ttk.Label(controls, text="Preview tick").pack(side="left")
        self.tick = tk.IntVar(value=0)
        ttk.Spinbox(controls, from_=0, to=100000, width=8, textvariable=self.tick).pack(side="left", padx=6)
        self.reduced = tk.BooleanVar(value=True)
        ttk.Checkbutton(controls, text="Reduced motion", variable=self.reduced).pack(side="left")
        ttk.Button(controls, text="Preview draft", command=lambda: self.guard(self.preview)).pack(side="right")
        self.picture = ttk.Label(right, text="Offscreen preview. Your scene stays unchanged if rendering fails.", anchor="center")
        self.picture.pack(fill="both", expand=True)
        self.note = tk.StringVar()
        ttk.Label(root, textvariable=self.note, padding=12).grid(row=3, column=0, sticky="ew")

    def guard(self, action):
        try:
            action()
        except (ValueError, RuntimeError, OSError, tk.TclError, RecursionError, KeyError, TypeError) as exc:
            messagebox.showerror("Scene unchanged by refused operation", str(exc), parent=self.root)

    def write_text(self, doc):
        self.text.delete("1.0", "end")
        self.text.insert("1.0", json.dumps(doc, indent=2, ensure_ascii=False, allow_nan=False))

    def install(self, state):
        self.document = state["document"]
        self.generation = state["generation"]
        self.write_text(self.document)
        binding = state.get("catalog_binding")
        warning = "  •  Legacy catalog unpinned; verify appearance before saving" if binding == "legacy-unpinned" else ""
        self.note.set(f"Studio revision {self.client.rev}  •  Latest saved generation {self.generation}{warning}")

    def ask(self, op, **kwargs):
        return self.client.ask(op, base=self.client.rev, **kwargs)

    def draft(self):
        raw = self.text.get("1.0", "end-1c")
        if len(raw.encode("utf-8")) > SCENE_LIMIT * 5:
            raise ValueError("Draft is too large")
        doc = scene_json(raw)
        compact = json.dumps(doc, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode("utf-8")
        if len(compact) > SCENE_LIMIT:
            raise ValueError("The scene exceeds 256 KiB")
        return doc

    @staticmethod
    def signature(doc):
        return json.dumps(doc, sort_keys=True, ensure_ascii=False, separators=(",", ":"), allow_nan=False)

    def confirm_discard(self):
        try:
            unchanged = self.signature(self.draft()) == self.signature(self.document)
        except (ValueError, RecursionError):
            unchanged = False
        return unchanged or messagebox.askyesno("Discard unapplied text?", "Replace the current text draft?", parent=self.root)

    def blank(self):
        if self.confirm_discard():
            self.install(self.ask("blank"))

    def read_file(self, caption, limit=SCENE_LIMIT):
        filename = filedialog.askopenfilename(title=caption, filetypes=[("Scene or motion JSON", "*.json"), ("All files", "*")], parent=self.root)
        if not filename:
            return None
        with open(filename, "rb") as stream:
            raw = stream.read(limit + 1)
        if len(raw) > limit:
            raise ValueError(f"Input exceeds {limit // 1024} KiB")
        return scene_json(raw.decode("utf-8"))

    def open(self):
        doc = self.read_file("Open a scene document", SCENE_LIMIT + 4096)
        if doc is not None and self.confirm_discard():
            self.install(self.ask("open", document=doc))

    def apply(self):
        self.install(self.ask("edit", document=self.draft()))

    def undo(self):
        if self.confirm_discard():
            self.install(self.ask("undo"))

    def save(self):
        if self.signature(self.draft()) != self.signature(self.document):
            raise ValueError("Apply the draft before saving")
        result = self.ask("save")
        self.generation = result["generation"]
        self.saved_signature = self.signature(self.document)
        warning = "; ".join(str(v) for v in (result.get("cleanup_warning"), result.get("sync_warning")) if v)
        self.note.set(f"Saved scene-{self.generation:020d}.json" + (f"  •  {warning}" if warning else ""))

    def add_object(self):
        doc = self.draft()
        used = {o["id"] for o in doc["objects"]}
        i = 1
        while f"object-{i}" in used:
            i += 1
        material = next((v["id"] for v in self.catalog if v["kind"] == "material"), None)
        if material is None:
            raise ValueError("This catalog has no usable material")
        doc["objects"].append(dict(id=f"object-{i}", position=[0, 0, 0], size=[1, 1, 1],
                                   rotation=[0, 0, 0, 1], mesh="box", finish="matte", material=material))
        self.write_text(doc)
        self.note.set("Object added to draft. Apply to accept it, or preview before applying.")

    def motion(self):
        doc = self.draft()
        if doc.get("version") not in (2, 3):
            raise ValueError("Motion imports require version 2 or 3")
        node = simpledialog.askstring("Import motion", "Target object ID", parent=self.root)
        if not node:
            return
        target = next((o for o in doc["objects"] if o["id"] == node), None)
        if target is None:
            raise ValueError("Unknown target object")
        track = self.read_file("Import catalog clip and authored translation keys")
        if track is not None:
            target["animation"] = track
            self.install(self.ask("edit", document=doc))

    def preview(self):
        reply = self.ask("preview", document=self.draft(), tick=self.tick.get(), reduced=self.reduced.get())
        photo = tk.PhotoImage(data=bytes.fromhex(reply["ppm_hex"]), format="PPM")
        self.picture.configure(image=photo, text="")
        self.picture.image = photo
        self.note.set("Offscreen preview  •  Not a gameplay frame  •  Document unchanged")

    def close(self):
        if not self.confirm_discard():
            return
        if self.signature(self.document) != self.saved_signature and not messagebox.askyesno(
                "Leave unsaved changes?", "The applied scene differs from the last save. Close without saving?", parent=self.root):
            return
        self.client.close()
        self.root.destroy()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary",type=Path,required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--project",type=Path,help="Existing campaign project mode")
    mode.add_argument("--scene",type=Path,help="Independent scene workspace directory")
    parser.add_argument("--catalog",type=Path,help="Optional content manifest for scene mode")
    parser.add_argument("--input",type=Path)
    parser.add_argument("--rules",type=Path)
    args=parser.parse_args()
    if (args.scene and (args.input or args.rules)) or (args.project and args.catalog):
        parser.error("--input/--rules apply to campaigns; --catalog applies to scenes")
    args.binary=args.binary.resolve()
    root=tk.Tk()
    try:
        if args.scene:
            SceneStudio(root,args)
        else:
            Studio(root,args)
    except Exception as exc:
        messagebox.showerror("Cannot open Aero Dream Studio",str(exc),parent=root)
        root.destroy()
        raise
    root.mainloop()


if __name__=="__main__":
    main()
