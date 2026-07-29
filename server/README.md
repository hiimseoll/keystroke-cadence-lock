# server/

GCP(CentOS) 서버에서 systemd 서비스로 상시 구동되는 경량 이벤트 수신 서버.
Pico W가 인증 이벤트를 `POST /events`로 전송하면 SQLite에 기록하고, 상황에 맞는 ntfy 토픽으로 모바일 푸시 알림을 보낸다.

## 파일 구성

| 파일 | 역할 |
|---|---|
| `server.py` | 외부 프레임워크 없이 Python 표준 라이브러리(`http.server.ThreadingHTTPServer`)만으로 구현한 HTTP 서버. `/events` POST body(JSON)를 파싱해 `insert_event()`로 SQLite에 기록하고, `maybe_notify()`로 이벤트 종류별 ntfy 알림 전송. `delay_secs`(오프라인 버퍼링된 이벤트가 실제 발생 후 얼마 지나 도착했는지)를 받아 서버 시각에서 역산해 `event_at`을 복원. `wrong_pin`/`lock_unlocked`+`wrong_rhythm`(DuressDetectMode 경보)/`wrong_rhythm`만(StrictAuthMode 거부)을 구분해 알림 문구를 다르게 보낸다 |
| `schema.sql` | SQLite `auth_events` 테이블 스키마. `event_at`, `lock_unlocked`/`wrong_pin`/`wrong_rhythm`(불리언), `reconstruction_error`, `retry_count` 컬럼. DB 최초 생성 시 1회 적용 |

## 실행 환경

- `server.py`의 `DB_PATH`가 가리키는 `data/events.db`(GCP 서버 로컬 경로, 이 저장소의 `data/`와는 별개)는 런타임에 생성되는 산출물이라 저장소에 포함되어 있지 않다
- `NTFY_BASE_URL`은 같은 서버 안에서 별도로 구동 중인 ntfy 인스턴스를 가리킨다(localhost)
- `ANOMALY_THRESHOLD`는 `src/model.rs`의 값과 동일하게 유지해야 하며, 모델 재학습 시 함께 갱신 필요
- 배포는 systemd 서비스로 등록해 상시 구동하며, 장애 진단은 `journalctl -u <서비스명>`으로 확인
