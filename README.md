# keystroke-cadence-lock (RP2040 / embassy-rp)

브랜치: `feat/wifi-db-logging` (`feat/onboard-cnn-inference`에서 분기)

PIN 입력 리듬을 학습해 인증에 활용하는 도어락 프로젝트. SAMD21 버전은 `setup/samd21-toolchain` 브랜치 참고. 이 문서는 RP2040 + embassy-rp 포팅 및 데이터 수집 진행 상황 기록.

## 타겟 하드웨어

- 보드: Raspberry Pi Pico W
- 칩: RP2040 (Cortex-M0+ 듀얼코어, 133MHz, 264KB SRAM, 외장 QSPI 플래시)
- WiFi(CYW43439): 온보드 LED 제어 + AP 연결(WPA2) + 이벤트 로깅용
- 키패드: 4x4 매트릭스, row=GP20/21/22/26, col=GP19/18/17/16
- UART0 TX: GP0 (Jetson Nano 또는 USB-시리얼 변환기로 데이터 전송용)
- 부저: GP11 (PWM_SLICE5 채널B), 인증 결과 피드백음 출력용

## 툴체인

타겟: `thumbv6m-none-eabi`

### Cargo.toml
```toml
[dependencies]
embassy-executor = { git = "https://github.com/embassy-rs/embassy.git", features = ["platform-cortex-m", "executor-thread", "defmt"] }
embassy-rp = { git = "https://github.com/embassy-rs/embassy.git", features = ["rp2040", "boot2-w25q080", "time-driver", "defmt"] }
embassy-time = { git = "https://github.com/embassy-rs/embassy.git", features = ["defmt", "defmt-timestamp-uptime"] }
embassy-sync = { git = "https://github.com/embassy-rs/embassy.git" }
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
```
embassy 계열 크레이트는 전부 같은 git 커밋으로 통일 (버전 불일치로 인한 이중 링크 문제 방지, 아래 트러블슈팅 참고).

### .cargo/config.toml
```toml
[build]
target = "thumbv6m-none-eabi"

[target.thumbv6m-none-eabi]
runner = "elf2uf2-rs -d"
```
Pico W는 실제 Raspberry Pi Pico이므로 `elf2uf2-rs -d`가 그대로 동작 (BOOTSEL 버튼 누른 채로 연결 → `cargo run`). 이 러너는 UF2로 플래시만 할 뿐 RTT 로그를 받아오지 않으므로, `defmt::info!`/`warn!` 로그를 실시간으로 보려면 별도 디버그 프로브(피코프로브 등)와 `probe-rs run` 조합이 필요함.

### memory.x / build.rs
SAMD21과 달리 RP2040은 플래시 앞부분에 2단계 부트로더(BOOT2) 영역이 필요:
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
BOOT2 바이너리 자체는 `embassy-rp`의 `boot2-w25q080` feature가 제공. build.rs는 memory.x를 링커 검색 경로에 등록하고 `link.x` 사용을 지시 (SAMD21 버전과 동일).

## 트러블슈팅 기록

### 툴체인 기본 설정
- **`embassy-rp` feature 이름**: 구버전(0.2.0 등)은 RP2040 단일 지원이라 별도 chip feature 불필요, 최신 버전은 RP235x도 지원하며 `rp2040`/`rp235xa`/`rp235xb` 중 명시적 선택 필요.
- **`embassy-executor` feature 이름 변경**: `arch-cortex-m` → `platform-cortex-m` (버전에 따라 다름).
- **`invalid instruction mnemonic 'sev'` 에러**: embassy/rustc 버그가 아니라 `.cargo/config.toml`을 `.config/config.toml`(오타)에 만들어서 타겟 지정이 안 먹혔던 것이 원인.

### cyw43 (WiFi 칩) 브링업
- **`PioSpi::new`/`cyw43::new` 인자 불일치**: 크레이트 버전마다 시그니처가 달라 문서/기억만으로는 안 맞음 — git 체크아웃 로컬 소스(`~/.cargo/git/checkouts/...`)를 직접 읽어서 정확한 시그니처 확인. 공식 예제(`examples/rp/src/bin/wifi_blinky.rs`)를 그대로 참고하는 게 제일 확실.
- **펌웨어 바이너리 3개 필요**: `43439A0.bin`, `43439A0_clm.bin`, `nvram_rp2040.bin` (처음엔 2개만 받아서 실패). `cyw43::aligned_bytes!` 매크로로 로드해야 함 (`include_bytes!`는 타입 불일치).
- **DMA 채널 2개 + 인터럽트 바인딩 필요**: `dma::Channel::new(p.DMA_CHx, Irqs)`로 감싸야 하고, `bind_interrupts!`에 `DMA_IRQ_0` 라인 추가 필요.
- **embassy-rp 이중 버전 링크 에러**: `cyw43-pio`(crates.io 버전)가 내부적으로 원하는 embassy-rp 버전과 우리가 지정한 버전이 달라 두 버전이 동시에 컴파일되며 대량의 에러 발생. embassy 계열을 전부 같은 git 커밋으로 통일해 해결.
- **`defmt` 관련 연쇄 에러**: `cyw43`가 내부적으로 `defmt` 매크로를 사용하므로 `panic-halt`로는 회피 불가. 게다가 `defmt`/`defmt-rtt`/`panic-probe`뿐 아니라 **embassy-executor/embassy-rp/embassy-time/cyw43/cyw43-pio 각각에도 `defmt` feature를 개별적으로 켜야** 함. 버전도 0.3/0.4대가 아니라 1.0.1/1.0.0/1.0.0 (공식 예제 Cargo.toml에서 확인).
- **`_defmt_panic` undefined symbol**: `panic-probe`가 `#[panic_handler]`는 자동 제공하지만, `defmt::panic!`/`unwrap!`이 쓰는 `_defmt_panic`은 사용자가 직접 등록해야 함:
  ```rust
  #[defmt::panic_handler]
  fn panic() -> ! {
      panic_probe::hard_fault();
  }
  ```
- **Cargo.lock 잔여물**: Cargo.toml을 여러 번 고치는 과정에서 이제 안 쓰는 옛날 버전이 lock 파일에 orphan으로 남아 에러의 원인처럼 보이는 경우가 있었음. `cargo tree -i <pkg>@<version>`으로 실제 의존 여부를 확인하거나, 의심되면 `rm Cargo.lock && cargo clean`으로 완전히 새로 풀어보는 게 확실.

### UART 데이터 수신 안 됨
- **증상**: 배선/포트 인식은 정상(Jetson 쪽 포트 오픈 성공, 전원 끄면 read error 발생 — 즉 전기적으로는 연결됨), 코드도 재빌드/재플래시 확인했는데도 데이터가 전혀 안 들어옴.
- **디버깅 순서**: (1) `logger.py`가 파싱 실패 시에도 반드시 에러 메시지를 출력하도록 되어 있어서, 그마저도 안 뜨면 파이썬 쪽 문제가 아니라 "애초에 바이트가 안 옴"으로 결론. (2) 키패드 로직 다 빼고 무조건 일정 주기로 전송하는 최소 테스트 코드로 UART 자체만 격리 검증.
- **원인**: Pico W GP0(UART0 TX)를 Jetson 헤더의 반대쪽 핀에 잘못 연결. 물리적 핀 위치 착오였음 — "GPIO 번호"와 "헤더 물리적 위치"가 다를 수 있다는 점 주의.

### GCP 방화벽 규칙이 만들어졌는데 적용이 안 됨
- **증상**: VPC network → 방화벽에 `tcp:8080` 인그레스 허용 규칙을 만들었는데도 외부에서 접속하면 curl이 응답 없이 멈춤(즉시 거부가 아니라 무응답 — 패킷이 조용히 드롭된다는 신호).
- **원인**: GCP 방화벽 규칙은 인스턴스가 아니라 VPC 네트워크 단위로 존재하고, 실제 적용 여부는 규칙의 `network`와 `targets`(대상 태그) 매칭으로만 결정됨. 문제의 규칙은 대상이 "모든 인스턴스"가 아니라 특정 네트워크 태그(`http`)로 좁혀져 있었는데, 정작 인스턴스엔 그 태그가 없어서 매칭이 안 됐던 것.
- **디버깅 방법**: VM 인스턴스의 네트워크 인터페이스 상세 화면 → "정책 보기" 탭에서 "이 NIC에 실제로 적용되는 규칙" 목록을 보면, 문제의 규칙이 아예 안 보여서 바로 확인 가능.
- **해결**: 규칙의 대상을 "네트워크의 모든 인스턴스"로 변경 (또는 인스턴스에 해당 네트워크 태그를 추가).

## 데이터 수집 프로토콜

### 키 매핑 (물리 배치: S1~4 / S5~8 / S9~12 / S13~16, 각 행 4개)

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
- `*` 입력 시: 온보드 LED ON, 타이밍 버퍼 초기화하고 녹음 시작
- 녹음 중 숫자 키: press/release 타임스탬프 기록
- `#` 입력 시: 지금까지 모은 타이밍으로 dwell/interval 계산 → UART 전송 → PIN/리듬 판정 → LED·부저 피드백 → 버퍼 초기화
- 녹음 중 `*`를 다시 누르면: 지금까지 모은 거 버리고 처음부터 재시작 (오타 시 별도 취소 키 없이 재입력으로 처리)

### UART 전송 포맷 (GP0, 115200bps 기본)
```
<자릿수>,<dwell1>,<dwell2>,...,<dwellN>,<interval1>,...,<intervalN-1>\n
```
자릿수(N)가 가변이라 맨 앞에 개수를 먼저 보내 파싱 가능하게 함.

### 수신/로깅
`data/logger.py` — Jetson Nano 40핀 헤더 UART(`/dev/ttyTHS1`)로 직결, pyserial로 라인 읽어서 CSV에 append. 컬럼: `timestamp, digit_count, dwell1..N, interval1..N-1` (가변 길이 대응). 헤더 행은 `timestamp, digit_count`만 명시 (나머지는 값 개수로 판단). Jetson Nano 없이 노트북에서 테스트할 땐 `--port /dev/ttyUSB0` 등으로 USB-시리얼 변환기 사용.

### 수집 절차
- 하루에 몰아서 X, 여러 날에 걸쳐 하루 8~10회, 조건(아침/저녁, 급함/여유) 섞기
- 목표 정상 샘플 70~100 (validation 세트 크기 확보를 위해 40~50에서 상향) → `data/normal_samples.csv`
- 모방 샘플: 타인 2~3명, PIN 노출 후 모방 입력 5~10회씩. 사람별로 `mimic_samples1.csv`, `mimic_samples2.csv` 식으로 파일 분리 저장 (evaluate.py가 `mimic_samples*.csv` 패턴을 자동 인식). 본인이 직접 재입력한 데이터는 모방이 아니라 정상 데이터이므로 `normal_samples.csv`에 포함.

## 학습 및 평가 (data/train.py, data/evaluate.py)

### train.py
- CSV에서 최빈 digit_count만 사용, 나머지 자릿수 세션 제외
- 물리적으로 불가능한 값(0~15000ms 범위 밖) 및 세션 총 소요시간이 중앙값의 2.5배를 넘는 이상치 제외
- train/val 분리 후 train 데이터 기준으로 z-score 정규화 파라미터 계산 (val 데이터 누출 방지)
- raw 값에 ±7ms 지터를 더해 augmentation
- 1D-CNN 오토인코더(Conv1d 인코더 → latent → Conv1d 디코더) 학습, early stopping 적용
- validation 복원오차의 95th percentile을 임계값으로 사용
- 학습 결과를 `model_checkpoint.pt`로 저장하고, 가중치/정규화 파라미터/임계값을 Rust `const` 배열 형태로 출력 (펌웨어에 직접 삽입 가능)

### evaluate.py
- 체크포인트를 불러와 정상 샘플 및 `mimic_samples*.csv` 각 파일에 대해 재평가
- 샘플별 복원오차와 통과/거부 여부, 파일(사람)별 요약, 전체 합산 오탐(false accept) 비율 출력

## 온디바이스 추론 (src/model.rs)

`data/train.py`가 출력한 Rust `const` 배열(정규화 파라미터, 임계값, 레이어별 가중치)을 그대로 붙여넣은 순수 연산 모듈. `no_std` 환경이라 외부 ML 크레이트 없이 배열/루프만으로 forward pass를 직접 구현:

- Conv1d(1→4채널, kernel=3, padding=1) + ReLU — 인코더
- flatten + Linear(28→3) — latent 벡터
- Linear(3→28) + ReLU, reshape + Conv1d(4→1, kernel=3, padding=1) — 디코더
- 입력과 복원 결과의 MSE를 `ANOMALY_THRESHOLD`와 비교해 이상 여부 판정

PyTorch `CadenceAutoencoder.forward()`와 연산 순서·flatten 방식(channel-major)을 동일하게 맞춰야 값이 일치하므로, 레이어 shape·padding 규칙을 정확히 대응시키는 게 핵심.

## PIN 비교 + 인증 결과 피드백

등록 PIN(4자리, `main.rs`의 `REGISTERED_PIN`)은 재학습 없이 바꿀 수 없는 구조라 PIN 변경 기능은 현재 스코프에서 제외. `#` 입력 완료 시:

1. 입력 자릿수/값을 `REGISTERED_PIN`과 비교 (자릿수부터 다르면 즉시 오류)
2. PIN이 맞으면 `model::is_anomalous()`로 리듬 판정
3. 결과를 `AuthOutcome`(`Success` / `WrongPin` / `RhythmAnomaly`)으로 분기 — `defmt` 로그는 각각 다르게 남기되(추후 원인별 분석 대비), LED·부저 동작은 현재 `WrongPin`과 `RhythmAnomaly` 둘 다 동일한 "실패" 신호로 처리 (PIN 정답 + 리듬 이상을 하드 락아웃이 아닌 소프트 신호로 다루는 원래 설계 방향 유지)

부저(GP11, PWM)는 낮은음·낮은 듀티비로 조용하게 울리도록 구성:
- 성공: 도(C3, 131Hz) → 솔(G3, 196Hz)
- 실패(PIN 오류 또는 리듬 이상): 도(C3) 3회
- 키 입력 중에는 소리 없음, `#` 완료 시점에만 재생

## WiFi 연결 + 이벤트 로깅

### 펌웨어: Control 공유 + 재연결 태스크
`cyw43::Control`은 LED 제어(메인 루프)와 AP 접속(`join`, WiFi 태스크)에서 동시에 필요해서, `embassy_sync::mutex::Mutex<NoopRawMutex, cyw43::Control>`로 감싸 `&'static` 참조를 양쪽에 공유. 단일 executor 구조라 `NoopRawMutex`(경합 없는 협조적 락)로 충분.

`wifi_task`는 짧은 주기(5초)로 돌면서 `WIFI_CONNECTED` 플래그(`AtomicBool`)가 `false`일 때만 `join()` 시도. 이미 연결된 상태에서 불필요한 재접속 시도로 인한 순간 끊김을 피하기 위함이지만, 반대로 "연결된 줄 알았는데 조용히 끊긴 경우"는 아직 감지 못 함 — embassy-net 링크 상태 이벤트로 보완 예정.

`join()` 성공 후 `stack.wait_config_up().await`로 DHCP까지 끝난 시점(L2 연결이 아니라 실제 IP 확보 시점)에야 `WIFI_CONNECTED = true`로 세팅. 연결 성공 시 `defmt::info!` 로그(프로브 있을 때만 확인 가능)와 별개로, 온보드 LED를 짧게 2번 깜빡여 프로브 없이도 눈으로 연결 확인 가능하게 함.

### 펌웨어: TCP/HTTP 클라이언트 (log_event)
`embassy-net`(DHCP) + `embedded-io-async`만으로, HTTP 클라이언트 크레이트(reqwless 등) 없이 `TcpSocket`에 HTTP/1.1 POST 요청을 직접 문자열로 만들어 전송 (고정 엔드포인트에 작은 JSON 하나 보내는 정도라 별도 크레이트 의존성 없이 충분).

`#` 완료 처리(`AuthOutcome` match) 안에서 각 분기가 `log_event(stack, lock_unlocked, wrong_pin, wrong_rhythm, error)`를 호출. `WIFI_CONNECTED`가 `false`면 함수 진입 즉시 리턴 — WiFi 미연결이어도 LED/부저 피드백은 항상 그대로 동작하고 DB 로깅만 건너뜀. 연결 상태면 서버 스키마와 동일한 필드로 JSON 바디를 만들어 `POST /events`로 전송 (`retry_count`는 아직 미구현이라 항상 `0`).

로깅 전송이 메인 루프 안에서 순차 실행되므로, 서버 응답이 느리거나 타임아웃(최대 5초)이면 그동안 다음 키 입력 스캔이 잠깐 멈춤 — 지금 스케일에선 문제 없는 수준이라 별도 태스크 분리는 보류.

### 서버: GCP CentOS + SQLite + 경량 HTTP 서버
GCP free tier(e2-micro, CentOS Stream 10) 인스턴스에 인증 이벤트 로그용 SQLite DB와 이를 받는 HTTP 서버를 구축. 소스는 `server/`에 로컬 저장소로 버전 관리하고, 실제 배포는 GCP 서버의 `~/keystroke-cadence-lock/`에 동일 파일을 올리는 방식 (자동 배포 스크립트는 아직 없음, 수동 복사).

- **DB 스키마** (`server/schema.sql`, 서버에는 `~/keystroke-cadence-lock/data/events.db`):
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
  타임스탬프는 Pico W에 RTC/NTP가 없어 서버가 이벤트를 받은 시각 기준으로 기록. `retry_count`는 아직 펌웨어에서 측정 안 함 (컬럼만 미리 준비, 기본값 0).
- **HTTP 서버** (`server/server.py`): 외부 의존성 없이 Python stdlib(`http.server`, `sqlite3`, `json`, `urllib.request`)만 사용. `POST /events`로 JSON 받아서 위 스키마 그대로 insert하고, 이벤트 종류에 맞는 ntfy 토픽으로 알림 전송.
- **상시 구동**: systemd 서비스(`keystroke-lock-server.service`)로 등록, 부팅 시 자동 시작 + 비정상 종료 시 재시작.
- **방화벽**: GCP VPC 방화벽(콘솔) + CentOS `firewalld` 양쪽 다 필요한 포트(`8080`, ntfy용 `8081`) 인그레스 허용 필요. GCP 방화벽 규칙 트러블슈팅은 위 트러블슈팅 기록 참고.

curl로 외부 → GCP 방화벽 → firewalld → systemd 서비스 → SQLite insert까지 전체 경로 검증 완료.

### 모바일 알림 (ntfy)
Qt6로 커스텀 앱을 만드는 대신, 자체 호스팅한 [ntfy](https://ntfy.sh)(오픈소스 pub/sub 알림 서버, 8081번 포트) + 공식 Android 앱 조합으로 대체. Firebase/Apple 개발자 계정, 커스텀 앱 개발 없이 앱이 완전히 종료된 상태에서도 알림 수신 가능.

- 이벤트 종류별로 토픽 3개 분리: `keystroke-lock-unlocked`, `keystroke-wrong-pin`, `keystroke-wrong-rhythm`
- 사용자가 원하는 토픽만 앱에서 구독/구독해제 — 이게 곧 "이벤트별 알림 토글" (별도 UI/코드 불필요)
- `server.py`의 `maybe_notify()`가 `insert_event()` 직후 호출되어, 해당 필드가 1인 이벤트만 그 토픽으로 `POST http://localhost:8081/<topic>` 전송
- 세 종류(문 열림/PIN 오류/리듬 이상) 전부 실기로 알림 수신 확인 완료

## 현재 상태

전체 파이프라인(키패드 스캔/디바운스 → cyw43 LED 피드백 → `*`/`#` 기반 가변 길이 PIN 구분 → UART 전송 → `data/logger.py` CSV 로깅 → `train.py`/`evaluate.py` 학습·평가 → 온디바이스 CNN 추론 → PIN 비교/부저 피드백 → WiFi AP 연결(DHCP) → 서버 이벤트 로깅 → ntfy 모바일 알림)까지 실기 + 서버 + 모바일 앱 전 구간 end-to-end로 검증됨. 정상 인증/PIN 오류/리듬 이상 세 케이스 전부 서버 SQLite 기록 및 휴대폰 알림까지 확인.

데이터셋 1차 fix: 정상 샘플 약 100개, 타인 모방 샘플 19개(2명) 기준 오탐(false accept) 비율 약 5% (1/19)로 학습을 마무리하고, 이 결과로 나온 가중치를 `src/model.rs`에 반영함. 추가 데이터 수집/재학습은 추후 개선 과제로 보류.

물리 잠금장치(서보/솔레노이드)는 사용하지 않기로 결정 — 대신 0.96인치 OLED(I2C)로 PIN 입력 상태 및 문 열림/닫힘 상태를 시각적으로 표시하는 방향으로 스코프 변경.

## 다음 단계

- 0.96인치 I2C OLED 연동 — PIN 입력 진행 상태, 문 열림/닫힘 상태 표시
- (선택) `retry_count` 실측 로직 추가, WiFi 링크 끊김 감지/재연결 보완
