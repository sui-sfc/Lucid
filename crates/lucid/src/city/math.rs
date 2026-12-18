//! スキャン都市で使う 3D ベクトル・行列演算・決定的乱数・補間ユーティリティ。
//!
//! 毎フレームのホットパスから呼ばれるため、ヒープ確保 (Vec) を一切行わずスタック配列で完結させる。

pub(crate) struct Rng(pub(crate) u32);

impl Rng {
    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    #[inline]
    pub(crate) fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
}

#[inline]
pub(crate) fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
pub(crate) fn hash01(a: u32, b: u32) -> f32 {
    (hash_u32(a.wrapping_mul(0x9e37_79b9) ^ hash_u32(b)) >> 8) as f32 / (1u32 << 24) as f32
}

#[inline]
pub(crate) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 点から線分までの距離 (2D)。
#[inline]
pub(crate) fn dist_seg(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l2 = (dx * dx + dz * dz).max(1e-6);
    let k = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / l2).clamp(0.0, 1.0);
    let (qx, qz) = (a[0] + dx * k - p[0], a[1] + dz * k - p[1]);
    (qx * qx + qz * qz).sqrt()
}

/// 2 点の距離
#[inline]
pub fn dist3(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    len(sub(*a, *b))
}

/// 点 p と、点 o を通る法線 n の平面との距離
#[inline]
pub fn plane_gap(o: [f32; 3], n: [f32; 3], p: [f32; 3]) -> f32 {
    dot(sub(p, o), n).abs()
}

#[inline]
pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub(crate) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub(crate) fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

#[inline]
pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[inline]
pub(crate) fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

#[inline]
pub(crate) fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-6);
    scale(a, 1.0 / l)
}

/// 右手系・深度 0..1 の透視投影 (列優先)。
pub(crate) fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fovy * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

pub(crate) fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = norm(sub(target, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ]
}

pub(crate) fn mat_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut c = [[0.0; 4]; 4];
    for j in 0..4 {
        for i in 0..4 {
            c[j][i] = a[0][i] * b[j][0] + a[1][i] * b[j][1] + a[2][i] * b[j][2] + a[3][i] * b[j][3];
        }
    }
    c
}

/// 4×4 行列の逆行列 (列優先、スタック確保のみ)。逆が無ければ単位行列
pub(crate) fn mat_inv(m: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let a = [
        m[0][0] as f64, m[0][1] as f64, m[0][2] as f64, m[0][3] as f64,
        m[1][0] as f64, m[1][1] as f64, m[1][2] as f64, m[1][3] as f64,
        m[2][0] as f64, m[2][1] as f64, m[2][2] as f64, m[2][3] as f64,
        m[3][0] as f64, m[3][1] as f64, m[3][2] as f64, m[3][3] as f64,
    ];
    let mut inv = [0.0f64; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15] + a[9] * a[7] * a[14] + a[13] * a[6] * a[11] - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15] - a[8] * a[7] * a[14] - a[12] * a[6] * a[11] + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15] + a[8] * a[7] * a[13] + a[12] * a[5] * a[11] - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14] - a[8] * a[6] * a[13] - a[12] * a[5] * a[10] + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15] - a[9] * a[3] * a[14] - a[13] * a[2] * a[11] + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15] + a[8] * a[3] * a[14] + a[12] * a[2] * a[11] - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15] - a[8] * a[3] * a[13] - a[12] * a[1] * a[11] + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14] + a[8] * a[2] * a[13] + a[12] * a[1] * a[10] - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15] + a[5] * a[3] * a[14] + a[13] * a[2] * a[7] - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15] - a[4] * a[3] * a[14] - a[12] * a[2] * a[7] + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15] + a[4] * a[3] * a[13] + a[12] * a[1] * a[7] - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14] - a[4] * a[2] * a[13] - a[12] * a[1] * a[6] + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11] - a[5] * a[3] * a[10] - a[9] * a[2] * a[7] + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11] + a[4] * a[3] * a[10] + a[8] * a[2] * a[7] - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11] - a[4] * a[3] * a[9] - a[8] * a[1] * a[7] + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10] + a[4] * a[2] * a[9] + a[8] * a[1] * a[6] - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-12 {
        return [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    }
    let inv_det = 1.0 / det;
    let mut out = [[0.0f32; 4]; 4];
    for i in 0..16 {
        out[i / 4][i % 4] = (inv[i] * inv_det) as f32;
    }
    out
}

/// ワールド座標をクリップ座標へ変換 (スタック配列のみ)。
#[inline]
pub(crate) fn clip_point(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 4] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        m[0][3] * p[0] + m[1][3] * p[1] + m[2][3] * p[2] + m[3][3],
    ]
}

/// ワールド座標を画面 (px) へ。カメラの後ろなら None (スタック確保のみ)。
#[inline]
pub fn project(m: &[[f32; 4]; 4], p: [f32; 3], w: f32, h: f32) -> Option<[f32; 2]> {
    let c = clip_point(m, p);
    if c[3] < 0.1 {
        return None;
    }
    let inv_w = 1.0 / c[3];
    let (x, y) = (c[0] * inv_w, c[1] * inv_w);
    Some([(x * 0.5 + 0.5) * w, (0.5 - y * 0.5) * h])
}

pub(crate) fn box_blur(v: &mut [f32], r: usize) {
    if r == 0 || v.len() < 2 {
        return;
    }
    let n = v.len();
    let mut pre = vec![0.0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + v[i] as f64;
    }
    for (i, x) in v.iter_mut().enumerate() {
        let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
        *x = ((pre[b] - pre[a]) / (b - a) as f64) as f32;
    }
}

/// 周期 span で繰り返す値の集合 set の中で、target にいちばん近いもの
pub(crate) fn snap_periodic(target: f32, set: &[f32], span: f32) -> f32 {
    let mut best = target;
    let mut bd = f32::INFINITY;
    for &a in set {
        let k = ((target - a) / span).round();
        for kk in [k - 1.0, k, k + 1.0] {
            let v = a + kk * span;
            let d = (v - target).abs();
            if d < bd {
                bd = d;
                best = v;
            }
        }
    }
    best
}

/// 3 成分線形補間
#[inline]
pub(crate) fn lerp3(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// RGB 色を輝度をほぼ保ちつつ色相回転 (ラジアン) する軽量ヘルパー。
#[inline]
pub(crate) fn rotate_hue_rgb(c: [f32; 3], rad: f32) -> [f32; 3] {
    if rad.abs() < 1e-4 {
        return c;
    }
    let (s, co) = rad.sin_cos();
    // Rodrigues 回転 (軸 = (1,1,1)/sqrt(3))
    let k = (1.0 - co) / 3.0;
    let s3 = s / 3.0f32.sqrt();
    let r = (co + k) * c[0] + (k - s3) * c[1] + (k + s3) * c[2];
    let g = (k + s3) * c[0] + (co + k) * c[1] + (k - s3) * c[2];
    let b = (k - s3) * c[0] + (k + s3) * c[1] + (co + k) * c[2];
    [r.max(0.0), g.max(0.0), b.max(0.0)]
}
