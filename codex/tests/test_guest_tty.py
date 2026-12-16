"""codex's terminal UI inside the guest: the engine in a pseudo-terminal (raw mode), then codex."""
import os
import re
import shutil
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ptydrive  # noqa: E402
from guest import RT, check, engine_options, fails, scenario  # noqa: E402
from ptydrive import squeezed  # noqa: E402

work = tempfile.mkdtemp(prefix="codex-tty-")


def wait_for(t, text, timeout):
    """Waits until the screen output, squeezed (codex moves the cursor between words), has `text`."""
    target = re.sub(r"\s+", "", text)
    end = time.time() + timeout
    while time.time() < end:
        if target in squeezed(t.all.decode(errors="replace")):
            return True
        t.read(0.3)
    return False


def since(t, mark):
    return squeezed(t.all[mark:].decode(errors="replace"))


t = ptydrive.Session([f"{RT}/bin/collabo-core-engine", *engine_options(work, {
    "provider": "compatible", "baseUrl": "http://localhost:18093/v1", "model": "mock-model",
    "sandboxMode": "read-only"})],
    cols=120, rows=40, env={"TERM": "xterm-256color"})
try:
    t.expect(r"root@collabo:\S*# ", 120)
    t.send("cd /work && codex\r")
    check("tty: codex's header, marked as the WASM port",
          wait_for(t, "OpenAI Codex", 120) and wait_for(t, "WASM native port for collaboCore", 10),
          since(t, 0)[-1500:])
    check("tty: the composer", wait_for(t, "Ask Codex to do anything", 60), since(t, 0)[-1500:])
    t.read(1.0)

    # A prompt and its streamed answer.
    scenario([{"text": "Hello from the mock model, in the terminal UI."}])
    mark = len(t.all)
    t.send("say hello")
    t.read(0.5)
    t.send("\r")
    check("tty: a prompt and its streamed answer", wait_for(t, "in the terminal UI.", 90), since(t, mark)[-1500:])
    t.read(1.0)

    # sandbox_mode = read-only: a command that writes asks first (on-request, the model asks).
    scenario([
        {"calls": [{"name": "exec_command", "arguments": {
            "cmd": "touch made-in-the-sandbox.txt", "sandbox_permissions": "require_escalated",
            "justification": "Make the file the user asked for"}}]},
        {"text": "Made the file."},
    ])
    mark = len(t.all)
    t.send("make a file")
    t.read(0.5)
    t.send("\r")
    asked = wait_for(t, "Would you like to run the following command?", 90) and wait_for(t, "touch made-in-the-sandbox.txt", 5)
    t.read(1.0)
    check("tty: the approval question shows the command", asked, since(t, mark)[-1500:])
    t.send("y")
    check("tty: approved, it ran in the guest on the host's folder",
          wait_for(t, "Made the file.", 90) and os.path.exists(os.path.join(work, "made-in-the-sandbox.txt")),
          since(t, mark)[-1500:])
    t.read(1.0)

    # Ctrl-C twice leaves codex, back in the guest's shell.
    mark = len(t.all)
    t.send("\x03")
    t.read(1.0)
    t.send("\x03")
    back = False
    end = time.time() + 60
    while time.time() < end and not back:
        t.read(0.5)
        back = re.search(rb"root@collabo:\S*# ", t.all[mark:]) is not None
    check("tty: Ctrl-C twice leaves codex", back, since(t, mark)[-800:])
except TimeoutError as error:
    check("tty: the session", False, str(error)[-2500:])
finally:
    t.close()
    shutil.rmtree(work, ignore_errors=True)

print(f"{len(fails)} failed" if fails else "all passed")
sys.exit(1 if fails else 0)
