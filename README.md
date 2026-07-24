# keystroke-cadence-lock

PIN 입력 리듬(키 간격/dwell time)을 CNN 오토인코더로 학습해 인증에 활용하는 도어락 펌웨어. 전체 프로젝트 기획은 `~/Documents/project/keystroke-cadence-lock/plan.md` 참고.

## 타겟 하드웨어

- **보드**: Seeeduino XIAO SAMD21
- **칩**: ATSAMD21G18A (Cortex-M0+, 48MHz, 256KB Flash, 32KB RAM)
- **부트로더**: UF2 (물리 리셋 버튼 없음 — 보드의 금박 RST 패드를 빠르게 두 번 접촉해서 진입. 성공하면 `Arduino`라는 이름으로 USB 드라이브 마운트됨)

## 툴체인 설정

```bash
rustup target add thumbv6m-none-eabi
```

### Cargo.toml
```toml
[dependencies]
atsamd-hal = { version = "0.16", features = ["samd21g", "unproven"] }
cortex-m = "0.7"
cortex-m-rt = "0.7"
embedded-hal = "0.2"
panic-halt = "0.2"
portable-atomic = { version = "1", features = ["unsafe-assume-single-core"] }
```

### `.cargo/config.toml`
```toml
[build]
target = "thumbv6m-none-eabi"

[target.thumbv6m-none-eabi]
runner = "elf2uf2-rs -d"
```
> `runner`은 실제로는 안 씀 (아래 "플래시 방법" 참고). `cargo build`/`cargo check`용 기본 타겟 설정 목적으로만 유효.

### `memory.x` (필수 — 없으면 링크는 성공하지만 결과물이 텅 빔)
```
MEMORY
{
  FLASH (rx) : ORIGIN = 0x00002000, LENGTH = 256K - 8K
  RAM (rwx)  : ORIGIN = 0x20000000, LENGTH = 32K
}
```
FLASH가 0x2000부터 시작하는 이유: 앞 8KB(0x0000~0x1FFF)는 UF2 부트로더 영역.

### `build.rs` (memory.x를 링커에 연결)
```rust
use std::env;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rustc-link-arg=-Tlink.x");
}
```

## 삽질 기록 (트러블슈팅)

- **`atsamd-hal` feature 이름은 `samd21g`** — `samd21g18a` 아님. 버전 0.16.0 기준.
- **`GClock`에 `.freq()` 없음** — private field라 접근 불가. `with_external_32kosc()`는 항상 GCLK0을 48MHz로 고정 설정하므로 그냥 `48_000_000` 하드코딩.
- **Cortex-M0+는 원자적 RMW 연산(`fetch_add` 등) 미지원** — LDREX/STREX 명령이 없는 하드웨어라 `core::sync::atomic::AtomicU32::fetch_add`가 컴파일 안 됨. `portable-atomic` 크레이트(`unsafe-assume-single-core` feature)로 대체. SAMD21은 싱글코어라 이 feature 사용 안전함.
- **`atsamd_hal::gpio::Error`가 `Debug` 미구현** — `.set_high().unwrap()` 같은 코드가 컴파일 안 됨. `let _ = pin.set_high();` (버림) 또는 `.unwrap_or(false)` (조건문에서 기본값) 패턴 사용.
- **`elf2uf2-rs -d`는 Raspberry Pi Pico 전용** — 자동 배포 기능이 Pico 마운트 이름을 하드코딩해서 찾기 때문에 SAMD21에서는 "Unable to find mounted pico" 에러만 남. → 아래 "플래시 방법"의 수동 방식으로 대체.
- **Fedora에서 UF2 드라이브 마운트가 무한 대기하는 경우** — `fwupd`, `ModemManager`가 새 USB 장치를 프로빙하면서 `udisks2` 마운트와 충돌. `sudo systemctl stop fwupd ModemManager` 후 재시도하면 해결됨.
- **⚠️ 가장 중요: 아두이노 D핀 번호 ≠ SAMD21 PORT 핀 번호.** 절대 숫자가 같다고 가정하면 안 됨 (예: D13 LED가 PA13이 아니라 실제로는 PA17). 반드시 보드의 `variant.cpp`(`g_APinDescription[]`)로 확인할 것.
- **PA03은 XIAO 보드 외부로 안 나와 있음** — 배선 시 사용 불가한 핀.

## D핀 ↔ 실제 PORT 핀 매핑 (XIAO SAMD21 variant.cpp 기준)

| D | 핀 | 비고 |
|---|---|---|
| D0 | PA02 | A0, DAC |
| D1 | PA04 | A1 |
| D2 | PA10 | A2 |
| D3 | PA11 | A3 |
| D4 | PA08 | A4, SDA |
| D5 | PA09 | A5, SCL |
| D6 | PB08 | A6, TX |
| D7 | PB09 | RX |
| D8 | PA07 | SCK |
| D9 | PA05 | MISO |
| D10 | PA06 | MOSI |
| D13 | PA17 | User LED |

## 플래시 방법 (UF2, `elf2uf2-rs -d` 대신 수동)

```bash
# 1. 빌드
cargo build

# 2. ELF → raw binary
arm-none-eabi-objcopy -O binary target/thumbv6m-none-eabi/debug/keystroke-cadence-lock firmware.bin

# 3. binary → uf2 (SAMD21 family, base 0x2000)
python3 uf2conv.py --family SAMD21 --base 0x2000 -o firmware.uf2 firmware.bin

# 4. 보드 금박 RST 패드 빠르게 두 번 탭 → 부트로더 진입 (주황 LED breathing)
# 5. 마운트된 드라이브에 복사
sudo cp firmware.uf2 /run/media/$USER/Arduino/
sync
```

마운트가 무한 대기하면 `sudo systemctl stop fwupd ModemManager` 먼저 실행.

## 현재 구현 상태

- [x] 매트릭스 키패드 스캔 (row/col GPIO)
- [x] 디바운스 로직 (press/release 확정)
- [x] press-to-press interval, dwell time 계산
- [x] 실물 보드에서 키 인식 확인 (LED 토글로 검증)
- [ ] UART로 interval/dwell 데이터 출력 (다음 단계 — 데이터 수집용)
- [ ] 정규화 + CNN 오토인코더 추론
- [ ] 잠금장치(서보/솔레노이드) 제어 연동
