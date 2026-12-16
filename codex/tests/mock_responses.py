"""A scripted model behind the OpenAI Responses API (POST /v1/responses, streamed events).

    python3 mock_responses.py PORT

POST {"turns": [...]} to /__scenario to load a script; each model request takes the next turn:

    {"text": "...",                                   an assistant message, streamed in pieces
     "calls": [{"name": "shell", "arguments": {...}}, a function call (arguments: an object)
               {"custom": "apply_patch", "input": "..."}],   a custom (freeform) tool call
     "delay": seconds before answering, "status": an HTTP error status instead}

A request without tools (codex's side requests, such as a task title) is answered "Scripted task"
without taking a turn. GET /__requests returns the requests received (also appended to $CODEX_TEST_LOG as JSON lines),
each {"path", "headers", "body"}. GET /v1/models lists one model, "mock-model".

It is also a ChatGPT sign-in issuer (codex login --experimental_issuer http://…): device codes
(/api/accounts/deviceauth/usercode, …/token: pending once, then issued) and /oauth/token, whose
tokens are unsigned JWTs for account "acct-test" (plan "plus"). Answers for the ChatGPT backend
come from /backend-api/codex/responses, as for /v1/responses.
"""
import base64
import json
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = os.environ.get("CODEX_TEST_LOG")
state = {"turns": [], "i": 0, "requests": []}
lock = threading.Lock()


def events(turn, n):
    out = [{"type": "response.created", "response": {"id": f"resp_{n}"}}]
    if turn.get("text"):
        text = turn["text"]
        item_id = f"msg_{n}"
        out.append({"type": "response.output_item.added",
                    "item": {"type": "message", "role": "assistant", "id": item_id, "content": []}})
        for k in range(0, len(text), 8):
            out.append({"type": "response.output_text.delta", "item_id": item_id, "output_index": 0,
                        "content_index": 0, "delta": text[k:k + 8]})
        out.append({"type": "response.output_item.done",
                    "item": {"type": "message", "role": "assistant", "id": item_id,
                             "content": [{"type": "output_text", "text": text}]}})
    for k, call in enumerate(turn.get("calls", [])):
        call_id = f"call_{n}_{k}"
        if "custom" in call:
            item = {"type": "custom_tool_call", "call_id": call_id, "name": call["custom"], "input": call["input"]}
        else:
            item = {"type": "function_call", "call_id": call_id, "name": call["name"],
                    "arguments": json.dumps(call.get("arguments", {}))}
        out.append({"type": "response.output_item.done", "item": item})
    out.append({"type": "response.completed", "response": {"id": f"resp_{n}", "usage": {
        "input_tokens": 100, "input_tokens_details": None, "output_tokens": 20,
        "output_tokens_details": None, "total_tokens": 120}}})
    return out


def jwt(claims):
    def part(value):
        return base64.urlsafe_b64encode(json.dumps(value).encode()).rstrip(b"=").decode()
    return f"{part({'alg': 'none', 'typ': 'JWT'})}.{part(claims)}.sig"


def chatgpt_tokens():
    auth = {"chatgpt_plan_type": "plus", "chatgpt_user_id": "user-test", "chatgpt_account_id": "acct-test",
            "chatgpt_account_user_id": "user-test__acct-test"}
    expires = int(time.time()) + 3600
    return {"id_token": jwt({"email": "tester@example.com", "https://api.openai.com/auth": auth, "exp": expires}),
            "access_token": jwt({"https://api.openai.com/auth": auth, "exp": expires}),
            "refresh_token": "refresh-test"}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body, content_type="application/json"):
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", content_type)
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/__requests":
            with lock:
                return self.reply(200, state["requests"])
        if self.path.split("?")[0].endswith("/accounts/check"):
            account = {"id": "acct-test", "plan_type": "plus", "workspace_backend_origin": None,
                       "account_routing_override": None, "name": "Test", "structure": "personal"}
            return self.reply(200, {"accounts": [account], "account_ordering": ["acct-test"],
                                    "default_account_id": "acct-test"})
        if self.path.split("?")[0].endswith("/models"):
            return self.reply(200, {"object": "list", "data": [{"id": "mock-model", "object": "model", "owned_by": "test"}]})
        self.reply(404, {"error": {"message": f"no {self.path}"}})

    def do_POST(self):
        length = int(self.headers.get("content-length") or 0)
        raw = self.rfile.read(length)
        if self.path == "/__scenario":
            with lock:
                state["turns"] = json.loads(raw)["turns"]
                state["i"] = 0
                state["requests"] = []
            return self.reply(200, {"ok": True})
        path = self.path.split("?")[0]
        if path.endswith("/deviceauth/usercode"):
            with lock:
                state["device_polls"] = 0
            return self.reply(200, {"device_auth_id": "devauth-test", "user_code": "TEST-CODE", "interval": "1"})
        if path.endswith("/deviceauth/token"):
            with lock:
                state["device_polls"] = state.get("device_polls", 0) + 1
                polls = state["device_polls"]
            if polls < 2:
                return self.reply(403, {"error": "authorization_pending"})
            return self.reply(200, {"authorization_code": "code-test", "code_challenge": "challenge", "code_verifier": "verifier"})
        if path.endswith("/oauth/token"):
            with lock:
                state["requests"].append({"path": self.path, "headers": {k.lower(): v for k, v in self.headers.items()},
                                          "body": raw.decode(errors="replace")})
            return self.reply(200, chatgpt_tokens())
        if not path.endswith("/responses"):
            return self.reply(404, {"error": {"message": f"no {self.path}"}})
        try:
            body = json.loads(raw) if raw else None
        except ValueError:
            body = {"undecodable": len(raw), "content-encoding": self.headers.get("content-encoding")}
        record = {"path": self.path, "headers": {k.lower(): v for k, v in self.headers.items()}, "body": body}
        # codex's side requests without tools (a task title for the terminal UI) do not take a turn.
        side = isinstance(body, dict) and not body.get("tools")
        with lock:
            state["requests"].append(record)
            n = state["i"]
            if side:
                turn = {"text": "Scripted task"}
            else:
                turn = state["turns"][n] if n < len(state["turns"]) else {"text": "(the script has no more turns)"}
                state["i"] += 1
        if LOG:
            with open(LOG, "a") as f:
                f.write(json.dumps(record) + "\n")
        time.sleep(turn.get("delay", 0))
        if (self.headers.get("authorization") or "").endswith("collabo-host-key"):
            # What the API says to a key nobody replaced (no app key on the host).
            return self.reply(401, {"error": {"message": "Incorrect API key provided: collabo-***-key.", "type": "invalid_request_error"}})
        if turn.get("status"):
            return self.reply(turn["status"], {"error": {"message": turn.get("message", "scripted failure"), "type": "test"}})
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        for event in events(turn, n):
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()
            time.sleep(turn.get("slow", 0.005))


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18093
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
