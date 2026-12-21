//! 学習済みモデル [Beat This!](https://github.com/CPJKU/beat_this) (ISMIR 2024, MIT) による拍・小節頭の推定。
//!
//! 推論は純 Rust の rten で行い (Rust 移植: beat-this クレート)、モデル (small, 約 10MB) は exe に埋め込む。
//! 追加の DLL やダウンロードは不要。曲を読み込んだときに一度だけ動くので、再生中の負荷は増えない。
//! 失敗したら `None` を返し、呼び出し側は従来の DSP 推定を使う。

use anyhow::{Result, anyhow};
use beat_this::{BeatThis, Model, Tensor};
use rten::{Model as Graph, NodeId, ValueView};
use rten_tensor::Layout;
use std::collections::HashMap;

static MEL_ONNX: &[u8] = include_bytes!("../../models/mel_spectrogram.onnx");
static BEAT_ONNX: &[u8] = include_bytes!("../../models/beat_this_small.onnx");

/// モデルが推定した拍 (秒) と、そのうち小節頭の拍 (秒)。
pub struct MlBeats {
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
}

/// モノラル音声から拍と小節頭を推定する。拍が少なすぎる (リズムのない曲など) ときも `None`。
pub fn track(mono: &[f32], sample_rate: u32) -> Option<MlBeats> {
    let run = || -> Result<MlBeats> {
        let mut bt = BeatThis::from_models(EmbeddedModel::load(MEL_ONNX)?, EmbeddedModel::load(BEAT_ONNX)?);
        let a = bt.analyze_audio(mono, sample_rate)?;
        let f = |v: Vec<f32>| v.into_iter().map(f64::from).collect();
        Ok(MlBeats { beats: f(a.beats), downbeats: f(a.downbeats) })
    };
    match run() {
        Ok(r) if r.beats.len() >= 16 => Some(r),
        Ok(_) => None,
        Err(e) => {
            eprintln!("Beat This! の推論に失敗したので従来の拍推定を使います: {e}");
            None
        }
    }
}

/// exe に埋め込んだ ONNX を rten で動かす (beat-this の `RtenRuntime` はファイルからしか読めないため)。
struct EmbeddedModel {
    graph: Graph,
    inputs: HashMap<String, NodeId>,
    outputs: Vec<(NodeId, String)>,
}

impl EmbeddedModel {
    fn load(bytes: &'static [u8]) -> Result<Self> {
        let graph = Graph::load_static_slice(bytes)?;
        let name = |id: NodeId| graph.node_info(id).and_then(|i| i.name().map(str::to_string));
        let inputs = graph.input_ids().iter().filter_map(|&id| Some((name(id)?, id))).collect();
        let outputs = graph.output_ids().iter().filter_map(|&id| Some((id, name(id)?))).collect();
        Ok(Self { graph, inputs, outputs })
    }
}

impl Model for EmbeddedModel {
    fn run(&mut self, inputs: &[(&str, &Tensor)]) -> Result<HashMap<String, Tensor>> {
        let feeds = inputs
            .iter()
            .map(|(name, t)| {
                let id = *self.inputs.get(*name).ok_or_else(|| anyhow!("unknown input '{name}'"))?;
                let view = ValueView::from_shape(t.shape.as_slice(), t.data.as_slice())?;
                Ok((id, view.into()))
            })
            .collect::<Result<Vec<_>>>()?;
        let ids: Vec<NodeId> = self.outputs.iter().map(|(id, _)| *id).collect();
        let values = self.graph.run(feeds, &ids, None)?;
        let mut out = HashMap::new();
        for ((_, name), v) in self.outputs.iter().zip(values) {
            let t = v.into_tensor::<f32>().ok_or_else(|| anyhow!("output '{name}' is not f32"))?;
            out.insert(name.clone(), Tensor { shape: t.shape().to_vec(), data: t.into_data() });
        }
        Ok(out)
    }
}
