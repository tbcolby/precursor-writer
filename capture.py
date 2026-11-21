"""Renode capture sequence for Writer (not yet run).

Run from xous-dev-toolkit:
    python3 scripts/renode_capture.py --app writer --script ../precursor-writer/capture.py

Contract: run(ctl, outdir) -> number of failed steps. The app is already launched.
Writer 0.3 uses F-keys (the device has no Escape): F1 menu, F2 preview,
F3 save, F4 back. Backspace goes back on list screens.
"""
import os

DOC = (
    "# My Document", "", "This is a **writer** app for Precursor.", "",
    "## Features", "", "- Markdown styling", "- Journal mode", "- Typewriter mode", "",
    "> Built for focused writing", "", "---",
)


def run(ctl, outdir) -> int:
    failures = 0

    def shot(name):
        nonlocal failures
        if not ctl.try_screenshot(os.path.join(outdir, name)):
            failures += 1

    ctl.sleep(2.0)
    shot("mode_select.png")                 # Home: Documents selected
    ctl.inject_line("")                     # Enter -> Documents
    ctl.sleep(1.0)
    ctl.inject_key("n")                     # new document
    ctl.sleep(1.0)
    for line in DOC:
        ctl.inject_line(line, after=0.5)
    ctl.sleep(1.0)
    shot("editor_edit.png")
    ctl.timed_key("F2", after=1.5)          # preview
    shot("editor_preview.png")
    ctl.timed_key("F2", after=1.0)          # back to editing
    ctl.timed_key("F3", after=1.5)          # save
    ctl.timed_key("F1", after=1.0)          # menu: Save / Preview / Export ...
    shot("editor_menu.png")
    ctl.timed_key("Down", after=0.7)
    ctl.timed_key("Down", after=0.7)
    ctl.inject_line("")                     # Export
    ctl.sleep(1.0)
    shot("export_menu.png")
    ctl.timed_key("F4", after=1.0)          # back to editor
    ctl.timed_key("F4", after=1.0)          # back to documents (saved, no prompt)
    shot("doc_list.png")
    ctl.timed_key("F4", after=1.0)          # home
    ctl.timed_key("Down", after=0.7)
    ctl.inject_line("")                     # Journal (needs the clock set)
    ctl.sleep(1.0)
    ctl.inject_line("Wrote the capture script today.", after=0.5)
    shot("journal.png")
    ctl.timed_key("F4", after=1.5)          # back (saves)
    ctl.timed_key("Down", after=0.7)
    ctl.inject_line("")                     # Typewriter
    ctl.sleep(1.0)
    ctl.inject_line("Forward only. No backspace, no second guessing.", after=0.5)
    shot("typewriter.png")
    ctl.timed_key("F4", after=1.0)          # summary
    shot("typewriter_summary.png")
    ctl.inject_key("k")                     # keep draft, home
    ctl.timed_key("F4", after=1.5)          # leave the app
    shot("left_app.png")
    return failures
