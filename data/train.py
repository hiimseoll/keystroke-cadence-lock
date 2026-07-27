#!/usr/bin/env python3
"""1D-CNN 오토인코더 학습 — 키 입력 리듬(dwell/interval) 이상탐지용.

normal_samples.csv를 읽어서 학습하고, 학습된 가중치/정규화 파라미터/임계값을
Rust const 배열 형태로 출력한다 (MCU 펌웨어에 그대로 붙여넣기용).
"""

import argparse
import csv
from collections import Counter

import numpy as np
import torch
import torch.nn as nn
from torch.utils.data import DataLoader, TensorDataset


def load_data(csv_path):
    rows = []
    with open(csv_path, newline="") as f:
        reader = csv.reader(f)
        next(reader)  # header
        for row in reader:
            if len(row) < 2:
                continue
            n = int(row[1])
            values = [int(x) for x in row[2:]]
            if len(values) != 2 * n - 1:
                continue
            rows.append((n, values))
    return rows


def filter_majority_length(rows):
    """가장 흔한 digit_count만 남기고 나머지(오타/다른 PIN 길이)는 제외."""
    counts = Counter(n for n, _ in rows)
    majority_n = counts.most_common(1)[0][0]
    filtered = [v for n, v in rows if n == majority_n]
    print(f"digit_count={majority_n} 샘플만 사용: {len(filtered)}/{len(rows)}개")
    return majority_n, filtered


def filter_implausible(X, max_ms=15000):
    """물리적으로 말이 안 되는 값(음수, 15초 초과 등)이 하나라도 있으면 그 행 전체 제외.
    UART 전송 글리치 등으로 값이 깨진 경우를 걸러냄 (통계적 이상치와는 다른, 데이터 손상 검사).
    """
    mask = np.all((X >= 0) & (X <= max_ms), axis=1)
    n_removed = int((~mask).sum())
    if n_removed > 0:
        print(f"손상된 데이터 {n_removed}개 행 제외 (값이 0~{max_ms}ms 범위 밖):")
        bad_rows = np.where(~mask)[0]
        for i in bad_rows:
            print(f"  - {X[i].tolist()}")
    return X[mask]


def filter_outliers(X, factor=2.5):
    """세션 총 소요시간(dwell+interval 합)이 중앙값의 factor배를 넘으면 이상치로 제외.
    (자릿수는 맞지만 중간에 방해받아 비정상적으로 오래 걸린 세션 등을 걸러냄)
    """
    total_duration = X.sum(axis=1)
    median = np.median(total_duration)
    threshold = median * factor
    mask = total_duration <= threshold
    n_removed = int((~mask).sum())
    if n_removed > 0:
        print(f"이상치 세션 {n_removed}개 제외 (중앙값 {median:.0f}ms의 {factor}배={threshold:.0f}ms 초과):")
        for i, dur in enumerate(total_duration):
            if not mask[i]:
                print(f"  - 총 {dur:.0f}ms, 값={X[i].tolist()}")
    return X[mask]


def augment(x, sigma_ms=7.0, n_copies=2):
    """raw ms 값에 정규분포 지터를 더해 학습 샘플을 늘림."""
    parts = [x]
    for _ in range(n_copies):
        noise = np.random.normal(0, sigma_ms, size=x.shape).astype(np.float32)
        parts.append(x + noise)
    return np.concatenate(parts, axis=0)


class CadenceAutoencoder(nn.Module):
    def __init__(self, input_len, latent_dim=3, hidden_channels=4):
        super().__init__()
        self.input_len = input_len
        self.hidden_channels = hidden_channels
        self.enc_conv = nn.Conv1d(1, hidden_channels, kernel_size=3, padding=1)
        self.enc_fc = nn.Linear(hidden_channels * input_len, latent_dim)
        self.dec_fc = nn.Linear(latent_dim, hidden_channels * input_len)
        self.dec_conv = nn.Conv1d(hidden_channels, 1, kernel_size=3, padding=1)

    def forward(self, x):
        h = torch.relu(self.enc_conv(x))
        h = h.flatten(1)
        z = self.enc_fc(h)
        h2 = torch.relu(self.dec_fc(z))
        h2 = h2.view(-1, self.hidden_channels, self.input_len)
        return self.dec_conv(h2)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--data", default="normal_samples.csv")
    parser.add_argument("--epochs", type=int, default=300)
    parser.add_argument("--latent-dim", type=int, default=3)
    parser.add_argument("--val-split", type=float, default=0.2)
    parser.add_argument("--seed", type=int, default=42)
    args = parser.parse_args()

    np.random.seed(args.seed)
    torch.manual_seed(args.seed)

    rows = load_data(args.data)
    if len(rows) < 10:
        print(f"경고: 샘플이 {len(rows)}개뿐입니다. 최소 20~30개는 모으고 다시 시도하세요.")
        return

    n_digits, samples = filter_majority_length(rows)
    X = np.array(samples, dtype=np.float32)  # (N, feature_len)
    feature_len = X.shape[1]
    print(f"입력 feature 길이: {feature_len} (dwell {n_digits}개 + interval {n_digits - 1}개)")

    X = filter_implausible(X)
    X = filter_outliers(X)
    print(f"이상치 제외 후 최종 샘플 수: {len(X)}")
    if len(X) < 10:
        print("경고: 이상치 제외 후 샘플이 너무 적습니다. 데이터를 더 모으거나 factor를 조정하세요.")
        return

    # --- train/val split (raw 값 기준) ---
    idx = np.arange(len(X))
    np.random.shuffle(idx)
    split = max(1, int(len(idx) * (1 - args.val_split)))
    train_idx, val_idx = idx[:split], idx[split:]
    X_train_raw, X_val_raw = X[train_idx], X[val_idx]

    # 정규화 파라미터는 train 데이터 기준으로만 계산 (val leakage 방지)
    mean = X_train_raw.mean(axis=0)
    std = X_train_raw.std(axis=0) + 1e-6

    # augmentation은 raw ms 값에 지터를 더한 뒤 정규화
    X_train_aug_raw = augment(X_train_raw, sigma_ms=7.0, n_copies=2)
    X_train_norm = ((X_train_aug_raw - mean) / std).astype(np.float32)
    X_val_norm = ((X_val_raw - mean) / std).astype(np.float32)

    train_loader = DataLoader(
        TensorDataset(torch.from_numpy(X_train_norm).unsqueeze(1)),
        batch_size=8, shuffle=True,
    )
    val_loader = DataLoader(
        TensorDataset(torch.from_numpy(X_val_norm).unsqueeze(1)),
        batch_size=8,
    )

    model = CadenceAutoencoder(feature_len, latent_dim=args.latent_dim)
    optimizer = torch.optim.Adam(model.parameters(), lr=1e-3)
    loss_fn = nn.MSELoss()

    best_val_loss = float("inf")
    best_state = None
    patience = 30
    no_improve = 0

    for epoch in range(args.epochs):
        model.train()
        train_loss = 0.0
        for (batch,) in train_loader:
            optimizer.zero_grad()
            out = model(batch)
            loss = loss_fn(out, batch)
            loss.backward()
            optimizer.step()
            train_loss += loss.item() * batch.size(0)
        train_loss /= len(train_loader.dataset)

        model.eval()
        val_loss = 0.0
        with torch.no_grad():
            for (batch,) in val_loader:
                out = model(batch)
                val_loss += loss_fn(out, batch).item() * batch.size(0)
        val_loss /= max(1, len(val_loader.dataset))

        if val_loss < best_val_loss:
            best_val_loss = val_loss
            best_state = {k: v.clone() for k, v in model.state_dict().items()}
            no_improve = 0
        else:
            no_improve += 1

        if epoch % 20 == 0:
            print(f"epoch {epoch:4d}  train={train_loss:.4f}  val={val_loss:.4f}")

        if no_improve >= patience:
            print(f"early stopping at epoch {epoch} (best val={best_val_loss:.4f})")
            break

    model.load_state_dict(best_state)

    # --- 임계값: validation 복원오차의 95th percentile ---
    model.eval()
    val_errors = []
    with torch.no_grad():
        for (batch,) in val_loader:
            out = model(batch)
            err = ((out - batch) ** 2).mean(dim=(1, 2))
            val_errors.extend(err.tolist())
    threshold = float(np.percentile(val_errors, 95)) if val_errors else float(best_val_loss)

    # --- 평가용 체크포인트 저장 (evaluate.py에서 사용) ---
    torch.save({
        "state_dict": model.state_dict(),
        "mean": mean,
        "std": std,
        "threshold": threshold,
        "feature_len": feature_len,
        "latent_dim": args.latent_dim,
        "n_digits": n_digits,
    }, "model_checkpoint.pt")
    print("체크포인트 저장: model_checkpoint.pt")
    print(f"\nvalidation 복원오차 임계값(95th percentile): {threshold:.4f}")

    export_rust_consts(model, mean, std, threshold, feature_len, args.latent_dim)


def export_rust_consts(model, mean, std, threshold, feature_len, latent_dim):
    def fmt(arr):
        return ", ".join(f"{v:.6f}" for v in arr)

    print("\n// ==== Rust const 배열 (main.rs에 붙여넣기) ====")
    print(f"const FEATURE_LEN: usize = {feature_len};")
    print(f"const LATENT_DIM: usize = {latent_dim};")
    print(f"const NORM_MEAN: [f32; FEATURE_LEN] = [{fmt(mean)}];")
    print(f"const NORM_STD: [f32; FEATURE_LEN] = [{fmt(std)}];")
    print(f"const ANOMALY_THRESHOLD: f32 = {threshold:.6f};")

    for name, tensor in model.state_dict().items():
        flat = tensor.flatten().tolist()
        rust_name = name.upper().replace(".", "_")
        print(f"// shape: {list(tensor.shape)}")
        print(f"const {rust_name}: [f32; {len(flat)}] = [{fmt(flat)}];")


if __name__ == "__main__":
    main()
