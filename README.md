# keystroke-cadence-lock (RP2040 / embassy-rp)

브랜치: `feat/rp2040-embassy-port` (`master`에서 분기)

PIN 입력 리듬을 학습해 인증에 활용하는 도어락 프로젝트. SAMD21 버전은 `setup/samd21-toolchain` 브랜치 참고. 이 문서는 RP2040 + embassy-rp 포팅 진행 상황 기록.

## 타겟 하드웨어

- 보드: Raspberry Pi Pico W
- 칩: RP2040 (Cortex-M0+ 듀얼코어, 133MHz, 264KB SRAM, 외장 QSPI 플래시)
- WiFi(CYW43439)는 현재 미사용. 향후 Firebase 로깅 확장 시 사용 예정.

## 툴체인

타겟: `thumbv6m-none-eabi` (SAMD21과 동일 아키텍처, rustup target 재설치 불필요)

### Cargo.toml
```toml
[dependencies]
embassy-executor = { version = "0.10", features = ["platform-cortex-m", "executor-thread"] }
embassy-rp = { version = "0.10", features = ["rp2040", "boot2-w25q080", "time-driver"] }
embassy-time = "0.5"
```

### .cargo/config.toml
```toml
[build]
target = "thumbv6m-none-eabi"

[target.thumbv6m-none-eabi]
runner = "elf2uf2-rs -d"
```
Pico W는 실제 Raspberry Pi Pico이므로 `elf2uf2-rs -d`가 그대로 동작 (SAMD21과 달리 별도 수동 변환 불필요).

### memory.x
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
RP2040은 SAMD21과 달리 플래시 앞부분에 2단계 부트로더(BOOT2) 영역이 필요. 실제 부트로더 바이너리는 `embassy-rp`의 `boot2-w25q080` feature가 제공.

### build.rs
memory.x를 링커 검색 경로에 등록하고 `link.x` 사용을 지시. SAMD21 버전과 동일한 내용.

## 트러블슈팅 기록

- **`embassy-rp` feature 이름**: 초기 crates.io 버전(0.2.0)에는 `rp2040` feature가 없었음 — 그 버전은 RP2040 단일 지원이라 별도 선택 불필요, 대신 `boot2-w25q080` 같은 boot2 종류만 선택. 이후 최신 버전(0.10.0)에서는 RP235x까지 같이 지원하게 되며 `rp2040`/`rp235xa`/`rp235xb` 중 명시적 선택이 다시 필요해짐.
- **`embassy-executor` feature 이름 변경**: `arch-cortex-m` → `platform-cortex-m`으로 개명됨 (버전에 따라 다름).
- **`invalid instruction mnemonic 'sev'` 에러**: embassy나 rustc 버그가 아니라 `.cargo/config.toml` 대신 `.config/config.toml`에 설정 파일을 만들어서 타겟 지정이 적용되지 않았던 것이 원인. 경로를 `.cargo/config.toml`로 바로잡아 해결.
- **git 의존성 → crates.io 버전 재전환**: 위 문제를 해결하기 전까지는 embassy 관련 크레이트 버그로 추정해 git 저장소 직접 참조로 전환했었음. 원인이 config 경로였음을 확인한 후, crates.io에 이미 배포된 0.10.0으로 되돌림 (git 의존성 대비 빌드 속도/재현성 이점).
- **`rp-pac` 관련 에러("must enable rp2040 or rp235x")**: `embassy-rp`에 칩 feature를 명시하지 않아 하위 크레이트(`rp-pac`)가 레지스터 정의를 생성하지 못해 발생. `rp2040` feature 추가로 해결.

## 현재 상태

- 툴체인 설정 완료, 링크까지 성공 확인 (`cargo build`)
- `src/main.rs`는 아직 기본 템플릿(`std`, `println!`) 상태 — 다음 단계에서 embassy-rp 기반 키패드 스캔 코드로 교체 예정
- 커밋: `build: configure embassy-rp toolchain for RP2040 Pico W`

## 다음 단계

- `src/main.rs`를 `#![no_std]` / embassy async 구조로 교체
- 매트릭스 키패드 스캔 + 디바운스 로직 포팅 (SAMD21 버전 로직 기반, GPIO API만 embassy-rp 방식으로 변경)
- 온보드 LED 확인 방식 결정 (Pico W는 GPIO 직결이 아니라 CYW43439 경유 필요)
