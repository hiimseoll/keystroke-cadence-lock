# keystroke-cadence-lock (RP2040 / embassy-rp)

<p align="center">
  <img src="docs/images/hardware.png" alt="키패드, OLED, RP2040이 브레드보드에 조립된 하드웨어 사진" width="500">
  <br>
  <sub>완성된 하드웨어 — RP2040(Pico W), 4x4 키패드, I2C OLED, 부저</sub>
  <br>
  <a href="https://drive.google.com/file/d/14EqH7eK0Z4EiU-GF3VuqNkVawSXuVXZv/view?resourcekey">시연 영상 보기</a>
</p>

PIN 입력 시 키를 누르는 리듬(dwell/interval)을 학습해 인증에 보조 신호로 사용하는 도어락 프로젝트. RP2040(Raspberry Pi Pico W) + embassy-rp로 키패드 입력, 온디바이스 CNN 추론, OLED UI, WiFi를 통한 서버 로깅 및 모바일 알림까지 구현되어 있다. SAMD21 기반 초기 버전은 `setup/samd21-toolchain` 브랜치 참고.

## 목차

- [빌드 및 플래시](#빌드-및-플래시)
- [타겟 하드웨어](#타겟-하드웨어)
- [툴체인](#툴체인)
- [데이터 수집 프로토콜](#데이터-수집-프로토콜)
- [학습 및 평가](#학습-및-평가-datatrainpy-dataevaluatepy)
- [온디바이스 추론](#온디바이스-추론-srcmodelrs)
- [PIN 비교 + 인증 결과 피드백](#pin-비교--인증-결과-피드백)
- [OLED UI](#oled-ui-srcoledrs)
- [WiFi 연결](#wifi-연결)
- [서버 및 알림](#서버-및-알림)
- [트러블슈팅 기록](#트러블슈팅-기록)
- [현재 상태](#현재-상태)
- [다음 단계](#다음-단계)
- [보류된 아이디어](#보류된-아이디어)

## 빌드 및 플래시

```bash
cargo build
cargo run
```

`cargo run`은 `.cargo/config.toml`의 `elf2uf2-rs -d` 러너로 UF2 플래시한다 (BOOTSEL 누른 채로 연결). 이 러너는 RTT 로그를 안 받아오므로, `defmt` 로그를 실시간으로 보려면 별도 디버그 프로브와 `probe-rs run`이 필요하다.

## 타겟 하드웨어

- 보드: Raspberry Pi Pico W
- 칩: RP2040 (Cortex-M0+ 듀얼코어, 133MHz, 264KB SRAM, 외장 QSPI 플래시)
- WiFi(CYW43439): 온보드 LED 제어, AP 연결(WPA2), 이벤트 로깅
- 키패드: 4x4 매트릭스, row=GP20/21/22/26, col=GP19/18/17/16
- UART0 TX: GP0 (Jetson Nano 또는 USB-시리얼 변환기로 데이터 전송)
- 부저: GP28 (PWM_SLICE6 채널A), 인증 결과 피드백음 출력
- OLED: 0.96인치 I2C SSD1306(128x64), SDA=GP10/SCL=GP11(I2C1), GP12=VCC 점프용/GP13=GND 점프용(둘 다 Input으로 미구동), 180도 회전 적용
- 인증 모드 스위치: GND가 공통인 3핀 스위치, GP1/GP2(둘 다 내부 풀업) — 아래 "인증 모드 선택" 참고

## 툴체인

타겟: `thumbv6m-none-eabi`

### Cargo.toml
```toml
[dependencies]
embassy-executor = { git = "https://github.com/embassy-rs/embassy.git", features = ["platform-cortex-m", "executor-thread", "defmt"] }
embassy-rp = { git = "https://github.com/embassy-rs/embassy.git", features = ["rp2040", "boot2-w25q080", "time-driver", "defmt"] }
embassy-time = { git = "https://github.com/embassy-rs/embassy.git", features = ["defmt", "defmt-timestamp-uptime"] }
embassy-sync = { git = "https://github.com/embassy-rs/embassy.git" }
embassy-net = { git = "https://github.com/embassy-rs/embassy.git", features = ["defmt", "tcp", "dhcpv4", "medium-ethernet", "proto-ipv4"] }
cyw43 = { git = "https://github.com/embassy-rs/embassy.git", features = ["defmt"] }
cyw43-pio = { git = "https://github.com/embassy-rs/embassy.git", features = ["defmt"] }
cortex-m-rt = "0.7"
cortex-m = { version = "0.7", features = ["critical-section-single-core"] }
static_cell = "2"
portable-atomic = { version = "1", features = ["critical-section"] }
defmt = "1.0.1"
defmt-rtt = "1.0.0"
panic-probe = { version = "1.0.0", features = ["print-defmt"] }
heapless = "0.8"
embedded-io-async = "0.7"
ssd1306 = "0.10.0"
embedded-graphics = "0.8.2"
display-interface = "0.5.0"
display-interface-spi = "0.5.0"
embedded-hal-bus = "0.3.0"
```
embassy 계열 크레이트는 전부 같은 git 커밋으로 통일한다 (버전 불일치로 인한 이중 링크 문제 방지, 트러블슈팅 참고).

### .cargo/config.toml
```toml
[build]
target = "thumbv6m-none-eabi"

[target.thumbv6m-none-eabi]
runner = "elf2uf2-rs -d"
```

### memory.x / build.rs
RP2040은 플래시 앞부분에 2단계 부트로더(BOOT2) 영역이 필요하다:
```
MEMORY {
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100
    RAM   : ORIGIN = 0x20000000, LENGTH = 256K
}

EXTERN(BOOT2_FIRMWARE)

SECTIONS {
    .boot2 ORIGIN(BOOT2) :
    {
        KEEP(*(.boot2));
    } > BOOT2
} INSERT BEFORE .text;
```
BOOT2 바이너리는 `embassy-rp`의 `boot2-w25q080` feature가 제공한다. build.rs는 memory.x를 링커 검색 경로에 등록하고 `link.x` 사용을 지시한다.

## 데이터 수집 프로토콜

### 키 매핑 (물리 배치: S1~4 / S5~8 / S9 ~ 12 / S13~16, 각 행 4개)

| 물리 스위치 | 값 |
|---|---|
| S13 | 1 |
| S9  | 2 |
| S5  | 3 |
| S14 | 4 |
| S10 | 5 |
| S6  | 6 |
| S15 | 7 |
| S11 | 8 |
| S7  | 9 |
| S12 | 0 |
| S16 | `*` (녹음 시작) |
| S8  | `#` (녹음 종료) |

S1, S2, S3, S4는 미사용.

### 입력 구분 방식
- `*`: LED ON, 버퍼 초기화, 녹음 시작
- 녹음 중 숫자 키: press/release 타임스탬프 기록
- `#`: dwell/interval 계산 → UART 전송 → PIN/리듬 판정 → LED·부저·OLED 피드백 → 버퍼 초기화
- 녹음 중 `*` 재입력: 지금까지 값 버리고 재시작

### 스캔 폴링 주기 (전력 절약)

USB로 전원을 받고 있지만 배터리 구동 도어락을 모방한다는 전제라, 유휴 상태의 소비전력도 신경 쓴다. 메인 루프는 `recording` 여부에 따라 폴링 주기를 바꾼다 (`types::ACTIVE_POLL_INTERVAL`/`IDLE_POLL_INTERVAL`):
- 녹음 중(`INPUT`): 200µs — 디바운스(`DEBOUNCE_MS=15ms`) 정확도를 위해 빠르게
- 유휴(`READY`): 20ms — CPU가 깨어나는 횟수를 100배 이상 줄임, embassy 실행기가 대기 중엔 WFE로 재우기 때문에 실제 절전 효과가 있음

RP2040의 진짜 딥슬립(dormant 모드)은 쓰지 않는다 — WiFi 칩이 RP2040의 클럭을 계속 필요로 해서 MCU를 완전히 재우면 WiFi 연결이 불안정해질 수 있고, 구현 난이도 대비 실익이 낮다고 판단했다.

### UART 전송 포맷 (GP0, 115200bps)
```
<자릿수>,<dwell1>,<dwell2>,...,<dwellN>,<interval1>,...,<intervalN-1>\n
```

### 수신/로깅
`data/logger.py` — Jetson Nano UART(`/dev/ttyTHS1`)로 읽어 CSV에 append. 컬럼: `timestamp, digit_count, dwell1..N, interval1..N-1` (가변 길이). 노트북 테스트 시 `--port /dev/ttyUSB0`.

### 수집 절차
- 여러 날에 걸쳐 하루 8~10회, 조건(아침/저녁, 급함/여유) 섞기
- 목표 정상 샘플 70~100 → `data/normal_samples.csv`
- 모방 샘플: 타인 2~3명, PIN 노출 후 5~10회씩. 사람별로 `mimic_samples1.csv` 등 파일 분리 (evaluate.py가 `mimic_samples*.csv` 자동 인식). 본인 재입력분은 정상 데이터로 취급해 `normal_samples.csv`에 포함.

## 학습 및 평가 (data/train.py, data/evaluate.py)

### train.py
- CSV에서 최빈 digit_count만 사용
- 물리적으로 불가능한 값(0~15000ms 범위 밖), 세션 총 소요시간이 중앙값의 2.5배 초과 이상치 제외
- train/val 분리 후 train 기준으로만 z-score 정규화 파라미터 계산 (누출 방지)
- raw 값에 ±7ms 지터로 augmentation
- 1D-CNN 오토인코더(Conv1d 인코더 → latent → Conv1d 디코더) 학습, early stopping
- validation 복원오차의 95th percentile을 임계값으로 사용
- `model_checkpoint.pt` 저장 + 가중치/정규화 파라미터/임계값을 Rust `const` 배열로 출력

### evaluate.py
- 정상 샘플 및 `mimic_samples*.csv` 각 파일 재평가, 오탐(false accept) 비율 출력

## 온디바이스 추론 (src/model.rs)

`train.py`가 출력한 Rust `const` 배열을 그대로 쓰는 순수 연산 모듈. `no_std`라 외부 ML 크레이트 없이 배열/루프로 forward pass를 직접 구현:

- Conv1d(1→4채널, k=3, pad=1) + ReLU — 인코더
- flatten + Linear(28→3) — latent
- Linear(3→28) + ReLU, reshape + Conv1d(4→1, k=3, pad=1) — 디코더
- 입력-복원 MSE를 `ANOMALY_THRESHOLD`와 비교

PyTorch `CadenceAutoencoder.forward()`와 연산 순서·flatten 방식(channel-major)을 동일하게 맞춰야 값이 일치한다.

## PIN 비교 + 인증 결과 피드백

등록 PIN(4자리, `types::REGISTERED_PIN`)은 재학습 없이 바꿀 수 없어 PIN 변경 기능은 스코프 밖이다. `#` 입력 완료 시:

1. 입력 자릿수/값을 `REGISTERED_PIN`과 비교
2. PIN이 맞으면 `model::is_anomalous()`로 리듬 판정
3. `AuthOutcome`(`Success` / `WrongPin` / `RhythmAnomaly`)으로 분기

**PIN이 하드 게이트, 리듬은 소프트 신호(duress detection)라는 게 핵심 설계 방향이다.** `WrongPin`만 문을 거부하고 재시도 횟수를 차감한다. `RhythmAnomaly`(PIN은 맞는데 리듬만 다름)는 `Success`와 동일하게 문을 열고 재시도 횟수도 리셋한다 — LED·부저·OLED가 정상 성공과 완전히 동일하게 동작한다(`grant_access` 공용 함수). 차이는 서버에만 남는다: `wrong_rhythm=1` 로깅 + ntfy 알림. 강요당한 상황에서 문을 거부하면 위험이 커지고, 겉으로 티가 나면 옆에서 지켜보는 사람이 눈치챌 수 있어서 이 두 가지를 감춰야 한다는 게 전제다.

부저(GP28, PWM, 50% 듀티비로 최대 음량):
- 성공(`Success`/`RhythmAnomaly` 공통): 도(C3, 131Hz) → 솔(G3, 196Hz)
- 실패(`WrongPin`, 또는 `StrictAuthMode`의 `RhythmAnomaly`): 도(C3) 3회
- 키 입력 중 소리 없음, `#` 완료 시점에만 재생

### 인증 모드 선택 (StrictAuthMode vs DuressDetectMode)

GND가 공통(pole)인 3핀 스위치를 GP1/GP2(둘 다 내부 풀업)에 연결해서 **부팅 시 1회만** 모드를 고정한다 (`types::AuthMode`, 재부팅 전까지 변경 불가):

- GND-GP2 연결: **`StrictAuthMode`** — `RhythmAnomaly`도 `WrongPin`과 동일하게 문을 거부하고 재시도를 차감한다.
- GND-GP1 연결: **`DuressDetectMode`(기본값)** — 위에서 설명한 대로 리듬 불일치는 문을 열고 로깅만 한다.
- 배선 불량 등으로 GP1/GP2 둘 다 HIGH로 읽히는 애매한 상태면 안전한 쪽인 `DuressDetectMode`로 기본 설정된다 (`StrictAuthMode`가 잘못 걸리면 본인이 잠길 위험이 있어서, 실패 시 더 안전한 쪽으로 fallback).

GP0(UART0 TX)은 스위치 배선에 쓰지 않는다 — 같은 핀을 겸용하면 UART 송신 파형에 스위치 판독값이 물려서 부팅 시점에 따라 모드가 불안정하게 읽힐 수 있다.

이 둘은 단순 기능 토글이 아니라 **서로 다른 보안 철학**이다. `StrictAuthMode`는 리듬을 실제 인증 요소로 써서 보안을 높이지만 duress 신호 기능 자체가 사라진다. `DuressDetectMode`는 PIN 단독 보안 수준(+ 사후 탐지)에 머물지만 강요 상황에 안전하다. 상황에 맞는 모드를 사용자가 물리 스위치로 직접 고르라는 의도다.

### 재시도 제한 및 잠금 (LockoutState)

브루트포스 방지용 연속 PIN 실패 카운트 (`types::LockoutState`, `MAX_RETRIES = 5`):

- `WrongPin`(또는 `StrictAuthMode`의 `RhythmAnomaly`)일 때만 `retries_left` 차감
- 0이 되면 LOCKED 상태로 30초(`LOCKOUT_SECS`) 카운트다운을 블로킹 루프로 실행 — 메인 루프가 멈추므로 그동안 모든 키 입력이 자동 무시된다 (WiFi/서버 태스크는 별도 태스크라 영향 없음)
- 카운트다운 종료 시 `retries_left`를 5로 리셋, READY로 복귀
- 문이 열리는 모든 경우(`Success`/`DuressDetectMode`의 `RhythmAnomaly`)는 `retries_left`를 5로 즉시 리셋

## OLED UI (src/oled.rs)

0.96인치 SSD1306(128x64)에 `ssd1306` + `embedded-graphics` + `display-interface-i2c`로 그린다. `Ssd1306<DI, ...>`가 인터페이스 타입 `DI`에 대해 제네릭이라 SPI/I2C 어느 쪽이든 재사용 가능 — 실제로 처음엔 SPI(`display-interface-spi` + `embedded-hal-bus`의 `ExclusiveDevice`로 CS 결합)로 브링업했다가, `oled.rs`는 전혀 안 건드리고 `main.rs`의 버스 초기화/`interface` 생성부만 교체해서 I2C로 넘어왔다.

`init_display()`에서 `DisplayRotation::Rotate180`(실장 방향에 맞춤)과 `display.set_brightness(Brightness::BRIGHTEST)`를 설정한다 — SSD1306은 컨트롤러 자체에 contrast 레지스터가 있어서 전원과 무관하게 소프트웨어로 밝기 조절 가능. I2C 클럭은 기본 100kHz 대신 400kHz(Fast mode)로 올려서 화면 갱신 시간을 줄였다 (이유는 트러블슈팅 기록 참고 — 리듬 측정 정확도와 직결된 문제였음).

화면 구성(위→아래, 가운데정렬):
- 우측 상단: WiFi 상태(연결 시만 "wifi ok", 작게)
- state: `READY` / `INPUT` / `AUTH SUCCESS` / `AUTH FAILED` / `LOCKED` (큰 글씨)
- "retry left: N" 또는(LOCKED) "time left: N"
- 구분선
- PIN 입력: 누른 자릿수만큼 `*`를 아주 큰 글씨로 실시간 표시

`*` 입력 시 READY→INPUT, 숫자마다 `*` 갱신, `#` 완료 시 결과를 3초(`RESULT_DISPLAY_SECS`) 보여준 뒤 READY 복귀. WiFi 연결은 별도 태스크에서 비동기로 일어나므로, 메인 루프가 유휴 상태에서도 매 스캔마다 WiFi 상태 변화를 감지해 화면을 갱신한다 (안 그러면 다음 키 입력 전까지 "wifi ok"가 안 뜸).

## WiFi 연결

`cyw43::Control`은 LED 제어(메인 루프)와 AP 접속(`wifi_task`)에서 동시에 필요해 `Mutex<NoopRawMutex, cyw43::Control>`로 감싸 공유한다 (단일 executor라 `NoopRawMutex`로 충분).

`wifi_task`는 5초 주기로 `WIFI_CONNECTED`가 `false`일 때만 `join()`을 시도한다. 연결 끊김 감지는 아직 없음 (embassy-net 링크 상태 이벤트로 보완 예정). `join()` 성공 후 `stack.wait_config_up()`으로 DHCP까지 끝나야 `WIFI_CONNECTED = true`. 연결 성공 시 LED를 2번 깜빡여 프로브 없이도 확인 가능하게 했다.

LED 제어는 `src/led.rs`의 `led::set()`을 통해 항상 `try_lock()`(non-blocking)으로만 시도한다 — `wifi_task`가 `join()` 중 락을 오래 잡고 있어도 락을 못 잡으면 LED 갱신만 건너뛰고 나머지(인증 로직, OLED, 부저)는 절대 안 막힌다. 자세한 배경은 트러블슈팅 기록 참고.

### TCP/HTTP 클라이언트 (log_event)

HTTP 클라이언트 크레이트(reqwless 등) 없이 `TcpSocket`에 HTTP/1.1 POST를 직접 문자열로 만들어 전송한다. WiFi 미연결이어도 LED/부저/OLED 피드백은 항상 동작하고 DB 로깅만 별도로 처리된다 (아래 오프라인 버퍼링 참고). `retry_count`는 `lockout.retries_left`의 실측값을 그대로 보낸다.

연결 수립(`connect()`)과 연결 후 통신 양쪽 다 5초 타임아웃을 건다 — 연결 수립은 `embassy-futures`의 `select`로 `connect()`와 타이머를 경합시켜서, 통신 자체는 `TcpSocket::set_timeout`으로 (자세한 배경은 트러블슈팅 기록 참고, 처음엔 연결 수립 쪽에 타임아웃이 없어서 메인 루프가 무한정 멈추는 버그가 있었음).

로깅이 메인 루프 안에서 순차 실행돼서, 서버 응답이 느리거나 타임아웃되면 다음 키 스캔이 잠깐 멈춘다. 지금 스케일에선 문제없어 별도 태스크 분리는 보류.

### 오프라인 이벤트 버퍼링

WiFi 미연결 상태에서 발생한 이벤트는 그냥 버리지 않고 `types::EVENT_BUFFER`(최대 `EVENT_BUFFER_CAPACITY=10`개, `heapless::Deque` 기반 링 버퍼, `CriticalSectionRawMutex`로 보호)에 쌓아둔다 — 가득 차면 가장 오래된 것부터 버린다. RAM에만 있어서 전원이 끊기거나 재부팅되면 유실된다 (플래시 영구 저장은 보류된 아이디어로 기록).

각 이벤트는 발생 시각을 `Instant::now()`(모노토닉, RTC 불필요)로 같이 저장한다. `wifi_task`가 연결된 상태에서 루프를 돌 때마다(5초 주기, 버퍼 비어있으면 즉시 반환이라 부담 없음) `flush_event_buffer()`로 버퍼를 순서대로 비운다 — 전송 시 "발생 후 몇 초 지났는지"(`delay_secs`)를 같이 보내고, 서버가 `받은 시각 - delay_secs`로 `event_at`을 보정한다. 전송에 실패하면 그 이벤트를 버퍼 앞쪽에 다시 넣고 이번 플러시는 중단, 다음 주기에 이어서 재시도한다.

## 서버 및 알림

### 이벤트 로깅 서버 (GCP + SQLite + HTTP)

GCP free tier(e2-micro, CentOS Stream 10)에 SQLite DB + HTTP 서버 구축. 소스는 `server/`에 버전 관리, 배포는 GCP 서버 `~/keystroke-cadence-lock/`에 수동 복사.

DB 스키마 (`server/schema.sql`):
```sql
CREATE TABLE auth_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    lock_unlocked INTEGER NOT NULL CHECK (lock_unlocked IN (0,1)),
    wrong_pin INTEGER NOT NULL CHECK (wrong_pin IN (0,1)),
    wrong_rhythm INTEGER NOT NULL CHECK (wrong_rhythm IN (0,1)),
    reconstruction_error REAL,
    retry_count INTEGER NOT NULL DEFAULT 0
);
```
타임스탬프는 서버가 이벤트를 받은 시각 기준(Pico W에 RTC/NTP 없음).

- HTTP 서버 (`server/server.py`): Python stdlib만 사용. `POST /events`로 insert + 이벤트 종류에 맞는 ntfy 토픽 알림.
- systemd 서비스(`keystroke-lock-server.service`)로 상시 구동.
- 방화벽: GCP VPC 방화벽(콘솔) + CentOS `firewalld` 양쪽 다 포트(`8080`, ntfy `8081`) 허용 필요.

### 모바일 알림 (ntfy)

Qt6 커스텀 앱 대신 자체 호스팅 [ntfy](https://ntfy.sh)(8081번) + 공식 Android 앱. Firebase/개발자 계정 없이, 앱이 완전히 종료돼도 알림 수신 가능.

- 토픽 3개: `keystroke-lock-unlocked`, `keystroke-wrong-pin`, `keystroke-wrong-rhythm`
- 원하는 토픽만 구독/해제하는 것이 곧 이벤트별 알림 토글
- `server.py`의 `maybe_notify()`가 해당 필드가 1인 이벤트만 그 토픽으로 전송, `lock_unlocked`/`wrong_pin`/`wrong_rhythm` 조합에 따라 메시지를 다르게 구성한다:
  - `lock_unlocked=1`만: 정상 성공 — "정상적으로 문이 열렸습니다."
  - `lock_unlocked=1` + `wrong_rhythm=1` (DuressDetectMode): 문은 열렸지만 리듬이 달랐다는 걸 강조해 두 토픽 모두에 "확인 필요" 문구로 전송
  - `wrong_rhythm=1`만(`lock_unlocked=0`, StrictAuthMode): 리듬 이상으로 거부됨을 명시
  - `wrong_pin=1`: PIN 오류
- 리듬 이상 메시지엔 `reconstruction_error`를 `ANOMALY_THRESHOLD`(`server.py`에 값 복사, 재학습 시 갱신 필요) 대비 배수로 환산해 "평소 기준의 약 N배 다름"으로 표기한다. 퍼센트 대신 배수를 쓴 이유는 상한을 임의로 정하지 않아도 되기 때문 (임계값 기준 100%로 잡으면 조금만 벗어나도 수백 %가 나와 이해하기 어려움).

## 트러블슈팅 기록

### 펌웨어

- **`embassy-rp` feature 이름**: 구버전은 RP2040 단일 지원이라 chip feature 불필요, 최신 버전은 `rp2040`/`rp235xa`/`rp235xb` 중 명시 선택 필요.
- **`embassy-executor` feature 이름 변경**: `arch-cortex-m` → `platform-cortex-m` (버전별로 다름).
- **`invalid instruction mnemonic 'sev'`**: embassy/rustc 버그가 아니라 `.cargo/config.toml`을 `.config/config.toml`(오타)에 만들어 타겟 지정이 안 먹힌 것이 원인.
- **`PioSpi::new`/`cyw43::new` 인자 불일치**: 크레이트 버전마다 시그니처가 달라 문서/기억으로는 안 맞음 — 로컬 git 체크아웃 소스나 공식 예제(`wifi_blinky.rs`)를 직접 확인하는 게 확실.
- **펌웨어 바이너리 3개 필요**: `43439A0.bin`, `43439A0_clm.bin`, `nvram_rp2040.bin`. `cyw43::aligned_bytes!`로 로드 (`include_bytes!`는 타입 불일치).
- **DMA 채널 2개 + 인터럽트 바인딩 필요**: `dma::Channel::new(p.DMA_CHx, Irqs)`로 감싸고 `bind_interrupts!`에 `DMA_IRQ_0` 추가.
- **embassy-rp 이중 버전 링크 에러**: `cyw43-pio`(crates.io)가 원하는 embassy-rp 버전이 지정 버전과 달라 발생. embassy 계열을 전부 같은 git 커밋으로 통일해 해결.
- **`defmt` 연쇄 에러**: `cyw43`가 내부적으로 `defmt`를 쓰므로 회피 불가. embassy-executor/embassy-rp/embassy-time/cyw43/cyw43-pio 각각에 `defmt` feature를 개별로 켜야 하고, 버전도 1.0.1/1.0.0/1.0.0이 필요 (공식 예제 Cargo.toml 기준).
- **`_defmt_panic` undefined symbol**: `panic-probe`의 `#[panic_handler]`는 자동이지만 `_defmt_panic`은 직접 등록해야 함:
  ```rust
  #[defmt::panic_handler]
  fn panic() -> ! {
      panic_probe::hard_fault();
  }
  ```
- **Cargo.lock 잔여물**: Cargo.toml을 여러 번 고치며 안 쓰는 옛 버전이 orphan으로 남아 에러 원인처럼 보인 적 있음. `rm Cargo.lock && cargo clean`으로 완전히 재해결하는 게 확실.
- **UART 데이터 수신 안 됨**: 배선은 전기적으로 정상인데 데이터가 전혀 안 들어옴. 최소 테스트 코드로 UART만 격리해 코드 문제가 아님을 확인. 원인은 GP0(UART0 TX)를 Jetson 헤더의 반대쪽 핀에 잘못 연결한 것 — GPIO 번호와 헤더 물리적 위치가 다를 수 있음에 주의.
- **I2C SDA/SCL 핀은 소프트웨어로 못 바꿈**: 처음 배선 계획에서 SCL=GP11/SDA=GP12로 잡았는데, RP2040은 각 GPIO의 I2C 역할(SDA vs SCL, I2C0 vs I2C1)이 실리콘에 고정돼 있어서(GP11=I2C1 SCL, GP12=I2C0 SDA — 서로 다른 버스) 이 조합 자체가 컴파일이 안 됨. SDA/SCL은 항상 같은 I2C 인스턴스 소속 핀 쌍(예: GP10=I2C1 SDA + GP11=I2C1 SCL)으로만 구성 가능. 직결 배선 순서를 고정하고 싶으면 GPIO 번호 자체를 그 순서에 맞는 조합으로 골라야 하고, 임의 조합이 꼭 필요하면 소프트웨어 비트뱅잉 I2C가 유일한 우회 방법.
- **WiFi 연결 전엔 키 입력이 전혀 반응 없음**: 전원 인가 후 "wifi ok"가 뜨기 전까지 키패드를 눌러도 LED/OLED/부저 아무 반응이 없었음. 원인은 `wifi_task`가 `join()` 시도 전체 기간 동안 `cyw43::Control` Mutex 락을 잡고 있는데, `handle_key`/`handle_submit`의 LED 제어 코드가 `control.lock().await`로 블로킹 대기를 해서였음 — 단일 태스크 메인 루프라 이 대기 지점에서 걸리면 키 스캔부터 OLED 갱신까지 전부 멈춤 (LED만의 문제가 아니라 입력 파이프라인 전체가 막힘). `try_lock()`(non-blocking)으로 바꿔서, 락을 못 잡으면 LED 갱신만 건너뛰고 나머지는 절대 안 막히도록 해결 (`src/led.rs`).
- **WiFi 연결 직후 PIN 정답 입력 시 시스템이 완전히 멈춤**: 위 버그를 고친 뒤에도, "PIN이 맞으면 멈추고 틀리면 정상 동작"하는 증상이 남아있었음. 원인 추적: PIN이 틀리면 `send_and_reset`이 CNN 추론을 건너뛰고 바로 반환되지만, PIN이 맞으면 리듬 판정(forward pass)까지 돌아서 `log_event` 도달이 조금 늦어짐 — 그 사이 마침 `WIFI_CONNECTED`가 `true`로 막 바뀌면 `log_event`가 실제로 서버에 TCP 연결을 시도하게 됨. 그런데 `TcpSocket::connect()`는 연결 수립(SYN) 단계 자체엔 타임아웃이 없음(기존에 걸어둔 `set_timeout(5초)`는 "연결 후 데이터가 안 올 때"만 적용, 최초 연결 시도는 대상이 아님). WiFi/DHCP가 막 끝난 직후는 ARP/링크가 완전히 안정되기 전이라 첫 연결 시도가 응답을 못 받고 무한정 대기할 수 있었고, 이게 메인 루프 전체를 멈춤 — WiFi 락 버그와 같은 패턴(어딘가의 무한 대기가 싱글 태스크 전체를 막음). `embassy-futures`의 `select`로 `connect()`와 5초 타이머를 경합시켜 명시적 타임아웃을 걸어 해결.
- **StrictAuthMode에서 리듬 인증이 계속 거부됨**: 체감상 평소와 같은 리듬으로 입력했는데도 `reconstruction_error`가 0.8, 0.9대로 임계값(0.575790)을 꾸준히 넘겨 거부됨. 원인은 OLED UI 추가 이후 생긴 타이밍 왜곡 — 숫자 키를 누를 때마다 `*` 개수를 실시간으로 키우려고 `handle_key` 안에서 `oled::render_screen()`을 동기적으로(`.await`) 기다리는데, I2C로 화면을 다시 그리는 몇 ms~수십 ms 동안 메인 루프가 다음 스캔을 못 함. 그 사이에 키를 떼거나(release 감지 지연 → dwell 과대측정) 다음 키를 누르면(press 감지 지연 → interval 과대측정) 실제보다 값이 부풀려짐. 학습 데이터는 OLED가 없던 시절(UART만 있던 때) 수집한 거라 이 지연이 반영 안 돼있었음. I2C 클럭을 기본 100kHz에서 400kHz(Fast mode)로 올려 화면 갱신 시간을 줄이는 것으로 완화. 근본적으로는 화면 렌더링을 스캔 루프에서 분리하는(별도 태스크) 게 더 확실하지만, 지금은 이 정도로 충분히 해결됨.

### 서버/인프라

- **GCP 방화벽 규칙이 적용 안 됨**: `tcp:8080` 인그레스 규칙을 만들었는데도 외부 접속이 무응답으로 멈춤(패킷 드롭). 원인은 규칙 대상이 "모든 인스턴스"가 아니라 특정 네트워크 태그(`http`)로 좁혀져 있었는데 인스턴스엔 그 태그가 없었던 것. NIC 상세 화면의 "정책 보기" 탭에서 실제 적용 규칙 목록으로 바로 확인 가능. 대상을 "모든 인스턴스"로 바꿔 해결.
- **서버에서 이벤트가 두 번씩 기록됨**: `POST /events` 한 번에 DB 행이 2개씩 생성됨. 펌웨어(`log_event` 호출 1곳만 확인됨)가 아니라 배포된 `server.py`에 `insert_event()` 호출이 중복돼 있던 것이 원인 — 로컬 저장소 사본은 정상이었음. 여러 차례 나눠서 코드를 붙여넣다 생긴 중복이라, 배포본과 로컬 사본을 주기적으로 diff해볼 필요가 있음.
- **WiFi 연결 후에도 이벤트/알림이 전혀 안 옴**: 원인은 배포된 `server.py`에 `SyntaxError`가 있어서 서비스가 기동 자체를 못 하고 재시작 루프(수백 번)를 돌고 있었던 것. 커밋 메시지(`git commit -m "..."`) 텍스트가 실수로 파일 안 문자열 리터럴 중간에 붙여넣기 되어 있었음 — 터미널 대신 편집기에 커밋 명령어를 붙여넣은 것으로 추정. `sudo journalctl -u keystroke-lock-server -n 50 --no-pager`로 트레이스백을 바로 확인해서 찾았음. `SyntaxError`는 모듈 로드 자체가 안 되는 거라 `do_POST`의 예외 처리로는 애초에 못 잡는 종류 — 다만 이 김에 예외 처리 범위를 `Exception` 전체로 넓혀서, 앞으로 다른 런타임 버그가 나도 요청 하나만 400으로 실패하고 서비스는 안 죽게 방어했음. 배포 전 로컬에서 `python3 -m py_compile server.py`로 문법 검증하는 습관을 들이는 게 좋음.

## 현재 상태

**하드웨어 제작 완성** (I2C OLED 전환까지 마무리, 추가 하드웨어 변경 계획 없음). 전체 파이프라인(키패드 → 온디바이스 CNN 추론 → PIN 비교/`AuthMode`(StrictAuthMode·DuressDetectMode)/재시도 제한 → 부저/OLED 피드백 → WiFi 연결 → 서버 로깅 → ntfy 알림)이 실기·서버·모바일 앱 전 구간 end-to-end로 동작 확인됐다. 정상 인증, PIN 오류, 리듬 이상(양쪽 모드), LOCKED 전환까지 OLED·서버 SQLite·휴대폰 알림 모두에서 확인. WiFi 미연결 중 발생한 이벤트를 버퍼링했다가 재연결 시 자동 전송하는 것까지 실기로 확인.

데이터셋 최종 확정: 정상 샘플 약 100개, 타인 모방 샘플 19개(2명) 기준 오탐 비율 약 5%(1/19). 가중치는 `src/model.rs`에 반영. 시간 관계상 모방 데이터는 이 2명 수집분으로 최종 마감하고 추가 수집/재학습은 진행하지 않는다 (재현 가능한 개선 과제로만 기록).

물리 잠금장치는 사용하지 않고 OLED로 상태를 표시하는 것으로 스코프를 확정했다.

## 다음 단계

1. 보고서 및 발표자료 작성

모델 검증 보강(모방 데이터 추가 수집)은 시간 관계상 진행하지 않기로 하고 현재 데이터셋으로 최종 마감했다.

보안 보완(우선순위 낮음): `POST /events` 인증 부재(공유 시크릿 헤더 등 필요), ntfy 토픽명이 추측 가능한 문자열(랜덤화 고려).

선택 사항: WiFi 링크 끊김 감지 및 재연결 보완, `send_event`가 응답 바이트 유무가 아니라 실제 HTTP 상태 코드(204)를 확인하도록 보완, 오프라인 버퍼 플래시 재시도 로직 검토(플래시 영구 저장은 보류된 아이디어로).

## 보류된 아이디어

- **강제개방 감지**: IR 물체 감지 센서로 문 열림/닫힘을 추적해 비인가 개방을 감지하는 아이디어. CNN 리듬 인증이라는 핵심과 무관한 별도 하드웨어 확장이라 보류.
- **모방 데이터 추가 수집 및 재평가**: 현재 타인 2명(19개 샘플) 기준으로 오탐 비율을 확정했다. 시간 관계상 추가 수집은 하지 않았지만, 더 많은 인원/샘플로 재평가하면 오탐 비율 추정치가 더 안정적으로 나올 것으로 예상된다.
