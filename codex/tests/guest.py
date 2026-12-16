"""Shared by the guest tests: the runtime, the scripted model, running a command in the guest."""
import json
import os
import subprocess
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
RT = os.environ.get("COLLABO_RUNTIME") or os.path.join(ROOT, "dist/runtime/collabo-core-linux-arm64")
# The add-on: the runtime's, or the one just built (out/).
ADDONS = os.environ.get("CODEX_ADDON_DIR") or (
    os.path.join(RT, "app/images/addons")
    if os.path.exists(os.path.join(RT, "app/images/addons/codex.cpio"))
    else os.path.join(ROOT, "addons/codex/out"))
MODEL_PORT = int(os.environ.get("CODEX_MOCK_PORT", "18093"))
BASE_URL = f"http://localhost:{MODEL_PORT}/v1"

fails = []


def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + ("" if ok else f"\n     {str(detail)[-2000:]}"), flush=True)
    if not ok:
        fails.append(name)


def scenario(turns):
    request = urllib.request.Request(f"http://127.0.0.1:{MODEL_PORT}/__scenario",
                                     data=json.dumps({"turns": turns}).encode(), method="POST")
    urllib.request.urlopen(request).read()


def requests():
    """The model requests since the last scenario, less codex's side requests (no tools)."""
    every = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{MODEL_PORT}/__requests").read())
    return [r for r in every if not isinstance(r.get("body"), dict) or r["body"].get("tools")]


def engine_options(work, settings=None):
    """The engine's options for a guest with the add-on, `work` mounted at /work."""
    settings = settings if settings is not None else {
        "provider": "compatible", "baseUrl": BASE_URL, "model": "mock-model"}
    options = ["--kernel", f"{RT}/app/images/vmlinux.wasm", "--initramfs", f"{RT}/app/images/initramfs.cpio",
               "--addon-dir", ADDONS, "--allow-loopback", "--mount", f"{work}:/work", "--addon", "codex"]
    # The tests talk to the scripted model only, never to OpenAI's services.
    for host in ("*.openai.com", "openai.com", "*.chatgpt.com", "chatgpt.com"):
        options += ["--deny", host]
    for key, value in settings.items():
        options += ["--addon-config", f"codex:{key}={value}"]
    return options


def guest(work, command, settings=None, extra=(), timeout=600):
    """Runs `command` (sh) in a fresh guest, in /work; returns (status, stdout, stderr)."""
    argv = [f"{RT}/bin/collabo-core-engine", "exec", *engine_options(work, settings), *extra,
            "--cwd", "/work", "--", "/bin/sh", "-c", command]
    process = subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
    return process.returncode, process.stdout, process.stderr


def function_outputs(request):
    """The tool results a model request carries: call_id -> output text."""
    out = {}
    for item in request["body"].get("input", []):
        if item.get("type") in ("function_call_output", "custom_tool_call_output"):
            output = item.get("output")
            if isinstance(output, list):
                output = "".join(part.get("text", "") for part in output if isinstance(part, dict))
            out[item["call_id"]] = output
    return out


def tool_names(request):
    names = []
    for tool in request["body"].get("tools", []):
        names.append(tool.get("name") or tool.get("type"))
    return names
