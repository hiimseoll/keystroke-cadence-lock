#!/usr/bin/env python3
"""경량 이벤트 수신 서버 — Pico W가 보내는 인증 이벤트를 SQLite에 기록하고,
해당 이벤트 종류에 맞는 ntfy 토픽으로 알림을 보낸다.
"""

import json
import sqlite3
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from datetime import datetime, timedelta, timezone

DB_PATH = "/home/theseol16/keystroke-cadence-lock/data/events.db"
PORT = 8080

NTFY_BASE_URL = "http://localhost:8081"  # 같은 서버 안에서 통신하므로 localhost

ANOMALY_THRESHOLD = 0.575790  # src/model.rs의 값과 동일하게 유지 (재학습 시 같이 갱신)

def insert_event(data: dict) -> None:
    delay_secs = int(data.get("delay_secs", 0))
    event_at = (
        (datetime.now(timezone.utc) - timedelta(seconds=delay_secs))
        .strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3]
        + "Z"
    )

    conn = sqlite3.connect(DB_PATH)
    try:
        conn.execute(
            """
            INSERT INTO auth_events (event_at, lock_unlocked, wrong_pin, wrong_rhythm, reconstruction_error, retry_count)
            VALUES (?, ?, ?, ?, ?, ?)
            """,
            (
                event_at,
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


def rhythm_deviation_multiplier(error) -> float | None:
    if error is None:
        return None
    return round(error / ANOMALY_THRESHOLD, 1)

def maybe_notify(data: dict) -> None:
    lock_unlocked = bool(data.get("lock_unlocked"))
    wrong_pin = bool(data.get("wrong_pin"))
    wrong_rhythm = bool(data.get("wrong_rhythm"))
    mult = rhythm_deviation_multiplier(data.get("reconstruction_error"))
    pct_text = f" (평소 기준의 약 {mult}배 다름)" if mult is not None else ""

    if wrong_pin:
        notify("keystroke-wrong-pin", "PIN 오류", "잘못된 PIN이 입력되었습니다.")
        return

    if lock_unlocked and wrong_rhythm:
        # DuressDetectMode: PIN은 맞아 문은 열렸지만 리듬이 평소와 다름 — 조용한 경보.
        notify(
            "keystroke-lock-unlocked",
            "문 열림 (확인 필요)",
            f"문이 열렸지만 입력 리듬이 평소와 달랐습니다.{pct_text} 협박/강요 상황일 수 있으니 확인해 주세요.",
        )
        notify(
            "keystroke-wrong-rhythm",
            "리듬 이상 (문 열림)",
            f"PIN은 맞았지만 리듬이 평소와 다릅니다.{pct_text} 문은 열렸습니다.",
        )
    elif lock_unlocked:
        notify("keystroke-lock-unlocked", "문 열림", "정상적으로 문이 열렸습니다.")
    elif wrong_rhythm:
        # StrictAuthMode: 리듬 이상으로 거부됨.
        notify(
            "keystroke-wrong-rhythm",
            "리듬 이상 감지 (거부됨)",
            f"PIN은 맞았지만 리듬이 달라 거부되었습니다.{pct_text}",
        )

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
        except Exception as e:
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
