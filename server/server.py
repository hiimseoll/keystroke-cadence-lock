#!/usr/bin/env python3
"""경량 이벤트 수신 서버 — Pico W가 보내는 인증 이벤트를 SQLite에 기록하고,
해당 이벤트 종류에 맞는 ntfy 토픽으로 알림을 보낸다.
"""

import json
import sqlite3
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DB_PATH = "/home/theseol16/keystroke-cadence-lock/data/events.db"
PORT = 8080

NTFY_BASE_URL = "http://localhost:8081"  # 같은 서버 안에서 통신하므로 localhost


def insert_event(data: dict) -> None:
    conn = sqlite3.connect(DB_PATH)
    try:
        conn.execute(
            """
            INSERT INTO auth_events (lock_unlocked, wrong_pin, wrong_rhythm, reconstruction_error, retry_count)
            VALUES (?, ?, ?, ?, ?)
            """,
            (
                int(bool(data["lock_unlocked"])),
                int(bool(data["wrong_pin"])),
                int(bool(data["wrong_rhythm"])),
                data.get("reconstruction_error"),
                int(data.get("retry_count", 0)),
            ),
        )
        conn.commit()
    finally:
        conn.close()


def notify(topic: str, title: str, message: str) -> None:
    req = urllib.request.Request(
        f"{NTFY_BASE_URL}/{topic}",
        data=message.encode("utf-8"),
        method="POST",
        headers={"Title": title.encode("utf-8")},
    )
    try:
        urllib.request.urlopen(req, timeout=5)
    except Exception:
        pass  # 알림 전송 실패해도 이벤트 로깅 자체는 이미 끝난 상태라 무시


def maybe_notify(data: dict) -> None:
    if data.get("lock_unlocked"):
        notify("keystroke-lock-unlocked", "문 열림", "정상적으로 문이 열렸습니다.")
    if data.get("wrong_pin"):
        notify("keystroke-wrong-pin", "PIN 오류", "잘못된 PIN이 입력되었습니다.")
    if data.get("wrong_rhythm"):
        error = data.get("reconstruction_error")
        msg = "PIN은 맞았지만 입력 리듬이 평소와 다릅니다."
        if error is not None:
            msg += f" (복원오차 {error:.3f})"
        notify("keystroke-wrong-rhythm", "리듬 이상 감지", msg)


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path != "/events":
            self.send_response(404)
            self.end_headers()
            return

        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length)

        try:
            data = json.loads(body)
            insert_event(data)
            maybe_notify(data)
        except (json.JSONDecodeError, KeyError, sqlite3.Error) as e:
            self.send_response(400)
            self.end_headers()
            self.wfile.write(str(e).encode())
            return

        self.send_response(204)
        self.end_headers()

    def log_message(self, fmt, *args):
        pass  # 기본 stderr 접근 로그 억제


if __name__ == "__main__":
    server = ThreadingHTTPServer(("0.0.0.0", PORT), Handler)
    print(f"listening on :{PORT}")
    server.serve_forever()
