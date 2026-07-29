# src/

RP2040(Pico W) 펌웨어. Rust, `no_std`/`no_main`, embassy 비동기 런타임 기반.
루트의 `Cargo.toml`로 빌드되며, 모든 모듈은 `main.rs`에서 `mod` 선언으로 연결된다.

## 파일 구성

| 파일 | 역할 |
|---|---|
| `main.rs` | 진입점. 페리페럴 초기화(GPIO/PWM/I2C/UART/PIO-SPI), 부팅 시 인증 모드 스위치 1회 읽기, WiFi 스택/태스크 기동, 메인 루프(키패드 스캔 → 인증 처리 → WiFi 상태 표시 → 적응형 폴링 대기) |
| `types.rs` | 공용 상수·타입·공유 상태. 핀맵/키맵, `AuthMode`(StrictAuthMode/DuressDetectMode), `LockoutState`, 폴링 간격 상수, 오프라인 이벤트 버퍼(`EVENT_BUFFER`)와 `BufferedEvent` 등. 다른 모듈은 이 파일의 정의를 가져다 쓴다 |
| `keypad.rs` | 4x4 매트릭스 키패드 스캔(`scan_matrix`)과 키 입력 처리(`handle_key`) — 디바운스, dwell 타임스탬프 기록, OLED 입력 화면 갱신 |
| `auth.rs` | PIN/리듬 판정 및 결과 처리(`handle_submit`). PIN 검증 후 `model`로 리듬 이상 여부를 판정하고, `AuthMode`에 따라 StrictAuthMode(리듬도 인증 요소로 거부)/DuressDetectMode(PIN만 맞으면 열고 리듬 이상은 로그만) 분기. LED/부저/OLED 표시와 서버 로깅(`wifi::log_event`) 호출 |
| `model.rs` | 학습된 1D-CNN 오토인코더(`CadenceAutoencoder`)의 온디바이스 forward pass. 가중치는 `data/train.py` 학습 결과에서 추출한 const 배열. `is_anomalous()`가 dwell/interval 7개 값을 받아 복원오차와 이상 여부를 반환 |
| `oled.rs` | SSD1306 OLED 렌더링. `Ssd1306<DI, ...>`가 인터페이스 타입에 제네릭이라 SPI/I2C 어느 쪽으로 연결해도 이 파일은 그대로 재사용됨(버스 초기화만 `main.rs`에서 분기) |
| `buzzer.rs` | GP28(PWM_SLICE6 채널A) 부저 톤 생성. 성공/실패 톤 재생 |
| `led.rs` | WiFi `cyw43::Control`이 Mutex로 공유되는 상황에서, 메인 루프의 LED 제어가 `wifi_task`의 `join()` 대기 때문에 멈추지 않도록 `try_lock()` 기반 non-blocking 제어만 제공 |
| `wifi.rs` | cyw43/네트워크 태스크, AP 연결·재연결, 서버(`POST /events`)로의 이벤트 전송. WiFi 미연결 시 이벤트를 `EVENT_BUFFER`에 쌓아두고 재연결 시 flush. 외부 HTTP 라이브러리 없이 TCP 소켓 위에 HTTP 요청을 직접 구성 |

## 모듈 간 흐름

```
main.rs
  ├─ keypad::scan_matrix / handle_key  → 키 입력, 타임스탬프 수집
  ├─ auth::handle_submit               → model::is_anomalous로 리듬 판정
  │     ├─ oled::render_screen          → 결과 화면 표시
  │     ├─ buzzer::play_*_tone          → 성공/실패 톤
  │     ├─ led::set                     → non-blocking LED
  │     └─ wifi::log_event              → 온라인 즉시 전송 / 오프라인 버퍼링
  └─ wifi::wifi_task                    → AP 연결 유지, 버퍼 flush
```
