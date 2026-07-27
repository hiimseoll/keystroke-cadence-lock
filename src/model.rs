//! 학습된 1D-CNN 오토인코더의 온디바이스 forward pass.
//! PyTorch CadenceAutoencoder(feature_len=7, latent_dim=3, hidden_channels=4)와
//! 정확히 동일한 구조. 가중치는 data/train.py 학습 결과에서 추출.

pub const FEATURE_LEN: usize = 7;
const LATENT_DIM: usize = 3;
const HIDDEN_CHANNELS: usize = 4;
const KERNEL_SIZE: usize = 3;

const NORM_MEAN: [f32; FEATURE_LEN] = [2024.987671, 140.962967, 145.691360, 168.308640, 2507.567871, 291.962952, 552.086426];
const NORM_STD: [f32; FEATURE_LEN] = [486.576965, 37.258007, 26.360113, 27.448559, 482.407532, 67.109909, 106.091637];
const ANOMALY_THRESHOLD: f32 = 0.575790;

const ENC_CONV_WEIGHT: [f32; 12] = [0.352712, 0.233226, -0.514211, 0.655411, -0.175399, 0.155884, -0.164766, 0.355707, 0.330262, -0.690760, 0.281082, -0.128908];
const ENC_CONV_BIAS: [f32; 4] = [0.891445, 0.120668, 0.156636, -0.084230];
const ENC_FC_WEIGHT: [f32; 84] = [0.181227, -0.017663, -0.023970, -0.061077, -0.046140, 0.119698, -0.176351, 0.072239, -0.205710, -0.018579, -0.104459, -0.296916, -0.044978, -0.162589, 0.089041, -0.061632, -0.010417, 0.037972, -0.088880, 0.019170, -0.029142, 0.049345, 0.001213, -0.013667, 0.106256, 0.110299, 0.052643, 0.016610, 0.162442, -0.114866, 0.046215, 0.087722, -0.022168, -0.004071, -0.209663, -0.019135, -0.366540, 0.026648, -0.120413, 0.098535, -0.100298, -0.093290, 0.032501, -0.158210, -0.074672, -0.046805, 0.003658, -0.068132, 0.122207, -0.170507, 0.181150, -0.062540, 0.058027, 0.033613, 0.216502, -0.067698, -0.013949, -0.260338, -0.201930, -0.021670, 0.112753, 0.016714, -0.018954, -0.012583, -0.043611, -0.149136, 0.185167, 0.252801, -0.132439, -0.011981, 0.134479, -0.113635, 0.032610, 0.018149, -0.039186, -0.047166, -0.002532, 0.056537, -0.244511, 0.097012, -0.036978, -0.078030, -0.181232, -0.039037];
const ENC_FC_BIAS: [f32; 3] = [-0.104799, 0.118401, -0.320287];
const DEC_FC_WEIGHT: [f32; 84] = [-0.338498, 0.049561, -0.271150, -0.515424, -0.355461, -0.408681, -0.513078, 0.375601, 0.437110, -0.067124, -0.751286, -0.098245, -0.405662, -0.147148, -0.451980, -0.345917, 0.039212, -0.306245, -0.194319, 0.120210, -0.467723, -0.256591, 0.002677, -0.217641, -0.206664, 0.512858, -0.215359, 0.769230, 0.086893, -0.394358, 0.572224, -0.142685, -0.156350, -0.354221, -0.443820, -0.021100, 0.137941, 0.055106, -0.558677, 0.906081, -0.377324, -0.012618, 0.383941, 0.481591, 0.249122, 0.361249, -0.306863, -0.036503, -0.167417, -0.095725, -0.398269, 0.379038, -0.268300, 0.436362, 0.272479, 0.514638, -0.086707, 0.138789, 0.485966, 0.059775, -0.292607, 0.642588, -0.169034, -0.262722, 0.413391, 0.038288, 0.013669, -0.515898, -0.192223, 0.300077, 0.077931, -0.364724, 0.036926, -0.297701, 0.336576, 0.270223, -0.559731, 0.221514, 0.470136, 0.054530, -0.325516, 0.188148, 0.154824, 0.303293];
const DEC_FC_BIAS: [f32; 28] = [0.179275, 0.172620, 0.312603, 0.270699, -0.347843, 0.068447, 0.105430, -0.254047, -0.019574, -0.014872, -0.014789, -0.266440, 0.069990, -0.049846, -0.338785, 0.791325, 0.250156, -0.150404, -0.374034, -0.656103, -0.204971, -0.356266, 0.165907, 0.200137, 0.119645, -0.452154, -0.391043, -0.240092];
const DEC_CONV_WEIGHT: [f32; 12] = [0.308670, -0.014297, -0.004611, 0.039403, -0.146443, -0.142081, 0.129730, -0.297532, 0.007814, -0.223859, 0.084765, 0.266374];
const DEC_CONV_BIAS: [f32; 1] = [-0.232137];

fn relu(x: f32) -> f32 {
    if x > 0.0 { x } else { 0.0 }
}

/// Conv1d(in=1, out=4, k=3, pad=1) + ReLU.
fn enc_conv(x: &[f32; FEATURE_LEN]) -> [[f32; FEATURE_LEN]; HIDDEN_CHANNELS] {
    let mut out = [[0f32; FEATURE_LEN]; HIDDEN_CHANNELS];
    for oc in 0..HIDDEN_CHANNELS {
        for t in 0..FEATURE_LEN {
            let mut sum = ENC_CONV_BIAS[oc];
            for k in 0..KERNEL_SIZE {
                let in_idx = t as isize + k as isize - 1; // padding=1
                if in_idx >= 0 && (in_idx as usize) < FEATURE_LEN {
                    sum += ENC_CONV_WEIGHT[oc * KERNEL_SIZE + k] * x[in_idx as usize];
                }
            }
            out[oc][t] = relu(sum);
        }
    }
    out
}

/// Conv1d(in=4, out=1, k=3, pad=1), 활성화 없음 (최종 출력층).
fn dec_conv(x: &[[f32; FEATURE_LEN]; HIDDEN_CHANNELS]) -> [f32; FEATURE_LEN] {
    let mut out = [0f32; FEATURE_LEN];
    for t in 0..FEATURE_LEN {
        let mut sum = DEC_CONV_BIAS[0];
        for ic in 0..HIDDEN_CHANNELS {
            for k in 0..KERNEL_SIZE {
                let in_idx = t as isize + k as isize - 1;
                if in_idx >= 0 && (in_idx as usize) < FEATURE_LEN {
                    sum += DEC_CONV_WEIGHT[ic * KERNEL_SIZE + k] * x[ic][in_idx as usize];
                }
            }
        }
        out[t] = sum;
    }
    out
}

/// 정규화된 입력의 복원오차(MSE)를 계산.
fn reconstruction_error(x_norm: &[f32; FEATURE_LEN]) -> f32 {
    let enc = enc_conv(x_norm);

    // flatten (channel-major) + Linear(28 -> 3)
    let mut flat = [0f32; HIDDEN_CHANNELS * FEATURE_LEN];
    for oc in 0..HIDDEN_CHANNELS {
        for t in 0..FEATURE_LEN {
            flat[oc * FEATURE_LEN + t] = enc[oc][t];
        }
    }
    let mut z = [0f32; LATENT_DIM];
    for o in 0..LATENT_DIM {
        let mut sum = ENC_FC_BIAS[o];
        for i in 0..flat.len() {
            sum += ENC_FC_WEIGHT[o * flat.len() + i] * flat[i];
        }
        z[o] = sum;
    }

    // Linear(3 -> 28) + ReLU
    let mut h2 = [0f32; HIDDEN_CHANNELS * FEATURE_LEN];
    for o in 0..h2.len() {
        let mut sum = DEC_FC_BIAS[o];
        for i in 0..LATENT_DIM {
            sum += DEC_FC_WEIGHT[o * LATENT_DIM + i] * z[i];
        }
        h2[o] = relu(sum);
    }

    // reshape (channel-major) + 디코더 conv
    let mut dec_in = [[0f32; FEATURE_LEN]; HIDDEN_CHANNELS];
    for ic in 0..HIDDEN_CHANNELS {
        for t in 0..FEATURE_LEN {
            dec_in[ic][t] = h2[ic * FEATURE_LEN + t];
        }
    }
    let out = dec_conv(&dec_in);

    let mut mse = 0f32;
    for t in 0..FEATURE_LEN {
        let diff = out[t] - x_norm[t];
        mse += diff * diff;
    }
    mse / FEATURE_LEN as f32
}

/// raw(ms) dwell+interval 7개를 받아 이상 여부 판정. true = 리듬 불일치(이상).
pub fn is_anomalous(raw: &[f32; FEATURE_LEN]) -> (bool, f32) {
    let mut norm = [0f32; FEATURE_LEN];
    for i in 0..FEATURE_LEN {
        norm[i] = (raw[i] - NORM_MEAN[i]) / NORM_STD[i];
    }
    let error = reconstruction_error(&norm);
    (error > ANOMALY_THRESHOLD, error)
}