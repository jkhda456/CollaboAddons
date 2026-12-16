"""codex inside the guest (engine exec), against mock_responses.py on 127.0.0.1:18093.

The guest reaches it as http://localhost:18093 through the host's request API (--allow-loopback).
"""
import json
import os
import shutil
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from guest import BASE_URL, check, fails, function_outputs, guest, requests, scenario, tool_names  # noqa: E402

work = tempfile.mkdtemp(prefix="codex-guest-")
EXEC = "codex exec --skip-git-repo-check"


def last_stdout(out):
    return out.strip().splitlines()[-1] if out.strip() else ""


# 1. An answer, through the host; the port says what it is; the app's settings are in effect.
scenario([{"text": "Hello from the mock model."}])
code, out, err = guest(work, f"{EXEC} 'say hello'")
r = requests()
check("exec: the answer on stdout", code == 0 and out.strip() == "Hello from the mock model.", (code, out, err[-1500:]))
check("exec: marked as the WASM port", "WASM native port for collaboCore" in err, err[-1500:])
check("exec: the app's settings (provider, model, no codex sandbox)",
      "provider: collabo" in err and "model: mock-model" in err and "sandbox: danger-full-access" in err, err[-1500:])
check("exec: the request went through the host, with codex's headers",
      len(r) == 1 and r[0]["headers"].get("originator") == "codex_exec" and "x-client-request-id" in r[0]["headers"],
      r[:1] and r[0]["headers"])
check("exec: codex's tools are offered", r and "exec_command" in tool_names(r[0]), r and tool_names(r[0]))
check("exec: no shell snapshot failure (busybox sh)", "Shell snapshot validation failed" not in err, err[-1500:])

# 2. Commands in the guest: through pipes and in a terminal; the files are the host's.
open(os.path.join(work, "main.py"), "w").write("print('v1')\n")
scenario([
    {"calls": [{"name": "exec_command", "arguments": {"cmd": "uname -m; cat main.py; sleep 1; echo done"}}]},
    {"calls": [{"name": "exec_command", "arguments": {"cmd": "tty; echo in-a-terminal", "tty": True}}]},
    {"text": "ran both"},
])
code, out, err = guest(work, f"{EXEC} 'run them'")
r = requests()
outputs = list(function_outputs(r[-1]).values()) if r else []
check("tools: a command through pipes ran in the guest (wasm), on the mounted files",
      len(outputs) == 2 and "wasm\nprint('v1')\n" in outputs[0] and "done" in outputs[0], outputs)
wall = [float(line.split()[2]) for line in (outputs[0] if outputs else "").splitlines() if line.startswith("Wall time:")]
check("tools: the command's wall time is measured (a second's sleep)", wall and 0.5 < wall[0] < 5, outputs[:1])
check("tools: a command in a terminal (its own session and controlling terminal)",
      len(outputs) == 2 and "/dev/pts/" in outputs[1] and "in-a-terminal" in outputs[1], outputs[1:])
check("tools: the final answer", last_stdout(out) == "ran both", (out, err[-800:]))

# 3. apply_patch edits a file of the host's.
patch = "*** Begin Patch\n*** Update File: main.py\n@@\n-print('v1')\n+print('v2')\n*** End Patch\n"
scenario([
    {"calls": [{"name": "exec_command", "arguments": {"cmd": f"apply_patch <<'EOF'\n{patch}EOF\n"}}]},
    {"text": "patched"},
])
code, out, err = guest(work, f"{EXEC} 'patch it'")
check("apply_patch: the host's file changed", open(os.path.join(work, "main.py")).read() == "print('v2')\n",
      (open(os.path.join(work, "main.py")).read(), err[-1500:]))

# 4. The OpenAI provider without a key on the host: a placeholder, and a message saying what to do.
scenario([{"text": "never reached"}])
code, out, err = guest(work, f"{EXEC} 'hello'", settings={"baseUrl": BASE_URL, "model": "mock-model"})
r = requests()
check("openai: codex needs no sign-in; it sends the placeholder key the host would replace",
      r and r[-1]["headers"].get("authorization") == "Bearer collabo-host-key", r[-1:] and r[-1]["headers"])
check("openai: no key on the host says what to do", "codex login --device-auth" in err, err[-1500:])

# 5. A plain-http server's key is in the guest's settings, and codex sends it.
scenario([{"text": "with the key"}])
code, out, err = guest(work, f"{EXEC} 'hello'", settings={"baseUrl": BASE_URL, "model": "mock-model", "apiKey": "sk-lan"})
r = requests()
check("openai at a plain-http URL: the app's key from the settings",
      out.strip() == "with the key" and r[-1]["headers"].get("authorization") == "Bearer sk-lan",
      (out, r[-1:] and r[-1]["headers"]))

# 6. A ChatGPT account: the sign-in by a one-time code (no browser in the sandbox) against the
#    scripted issuer, kept in the app's home folder (a mount), then the ChatGPT backend.
chatgpt = {"auth": "chatgpt", "home": "/work/.codex", "model": "mock-model"}
code, out, err = guest(work, "codex login --experimental_issuer http://localhost:18093 </dev/null; echo rc=$?",
                       settings=chatgpt)
auth_file = os.path.join(work, ".codex", "auth.json")
check("chatgpt: `codex login` shows a one-time code instead of opening a browser", "TEST-CODE" in out + err, (out, err[-1500:]))
check("chatgpt: the sign-in is kept in the app's home folder",
      os.path.exists(auth_file) and json.load(open(auth_file)).get("tokens", {}).get("account_id") == "acct-test",
      open(auth_file).read() if os.path.exists(auth_file) else (out, err[-1500:]))
code, out, err = guest(work, "codex login status", settings=chatgpt)
check("chatgpt: a new sandbox is still signed in", "ChatGPT" in out + err, (out, err[-800:]))
# The ChatGPT backend only takes https origins, so the scripted model cannot stand in for it: the
# host's policy (the tests deny OpenAI's hosts) shows where codex goes, with --log-requests.
code, out, err = guest(work, f"{EXEC} 'hello'", settings=chatgpt, extra=["--log-requests"])
check("chatgpt: codex goes to the ChatGPT backend for the account, through the host's policy",
      "blocked GET https://chatgpt.com/backend-api/wham/accounts/check" in err
      and "https://chatgpt.com/backend-api/codex/models" in err,
      "\n".join(line for line in err.splitlines() if "chatgpt.com" in line)[-1500:] or err[-1500:])
check("chatgpt: a refusal by the host's policy is shown as such",
      "collaboCore host (denied): blocked by the network policy" in err, err[-1500:])

shutil.rmtree(work, ignore_errors=True)
print(f"{len(fails)} failed" if fails else "all passed")
sys.exit(1 if fails else 0)
