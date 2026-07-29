# data/

키 입력 리듬(dwell/interval) 데이터 수집, CNN 오토인코더 학습, 평가용 오프보드 Python 스크립트.
MCU 펌웨어(`src/`)와 별개로, PC/Jetson 등에서 실행한다.

## 파일 구성

| 파일 | 역할 |
|---|---|
| `logger.py` | Pico W가 UART로 보내는 `<자릿수>,<dwell1..N>,<interval1..N-1>` 형식의 키 입력 타이밍을 시리얼로 수신해 CSV(`normal_samples.csv` 등)로 누적 로깅 |
| `train.py` | `CadenceAutoencoder`(1D-CNN, Conv1d-FC-FC-Conv1d 구조) 정의 및 학습. CSV를 읽어 자릿수 다수결 필터링 → 손상값/이상치 제외 → 지터 augmentation → train/val 분리 학습. 학습 후 검증 복원오차의 95th percentile을 임계값으로 산출하고, 가중치·정규화 파라미터·임계값을 `model_checkpoint.pt`로 저장 + `src/model.rs`에 붙여넣을 Rust const 배열 형태로 콘솔 출력 |
| `evaluate.py` | 저장된 `model_checkpoint.pt`로 정상 샘플(대부분 통과해야 함)과 모방 샘플(`mimic_samples*.csv`, 대부분 거부되어야 함)을 재평가해 임계값이 실제로 잘 작동하는지 확인. 모방 샘플은 사람별 파일을 자동으로 찾아 개인별 + 합산 오탐(false accept)률을 출력 |
| `model_checkpoint.pt` | `train.py`가 생성하는 학습 결과물(가중치, 정규화 mean/std, 임계값, feature 길이 등). `evaluate.py`가 이 파일을 읽어 재평가한다 |

## 데이터 흐름

```
logger.py (실기에서 UART 수신 → CSV 누적)
    ↓ normal_samples.csv / mimic_samples*.csv
train.py (필터링 → augmentation → 학습 → 임계값 산출)
    ↓ model_checkpoint.pt                 ↓ Rust const 배열 출력
evaluate.py (정상/모방 샘플 재평가)      src/model.rs (온디바이스 forward pass에 반영)
```

`normal_samples.csv`/`mimic_samples*.csv` 원본 데이터는 저장소에 포함되어 있지 않다(수집한 PC/보드 로컬에 위치). `logger.py` 실행 시 자동 생성된다.
