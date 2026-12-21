//! LLM の返答 (JSON) を読み取り、辞書の解析結果に重ねる。

use super::*;

/// Qwen3 / QwQ / DeepSeek-R1 などの思考タグ (`<think>...</think>`) を除去してから JSON を読む。
pub(super) fn strip_think_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "<think>".len()..];
        if let Some(end) = after.find("</think>") {
            rest = &after[end + "</think>".len()..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// LLM の応答を読む。思考タグやコードブロック・前置きが付いていても、最初の `{` から最後の `}` までを JSON として読む。
/// 返り値は `chunk` と同じ並び。
pub fn parse_response(text: &str, chunk: &[usize]) -> Vec<Option<LlmLine>> {
    let mut out = vec![None; chunk.len()];
    let cleaned = strip_think_tags(text);
    let text = cleaned.as_str();
    let v: Value = match serde_json::from_str(text.trim()) {
        Ok(v) => v,
        Err(_) => {
            let (Some(a), Some(b)) = (text.find(['{', '[']), text.rfind(['}', ']'])) else { return out };
            match serde_json::from_str(&text[a..=b]) {
                Ok(v) => v,
                Err(_) => return out,
            }
        }
    };
    let items: Vec<Value> = match v {
        Value::Array(a) => a,
        Value::Object(ref o) => match o.get("lines") {
            Some(Value::Array(a)) => a.clone(),
            _ if o.contains_key("emotion") || o.contains_key("wire") => vec![v.clone()],
            _ => return out,
        },
        _ => return out,
    };
    for (k, item) in items.iter().enumerate() {
        // 行番号があればそれで、無ければ並び順で対応させる
        let slot = item["i"].as_u64().and_then(|i| chunk.iter().position(|&c| c as u64 == i)).or((k < chunk.len()).then_some(k));
        if let Some(slot) = slot
            && out[slot].is_none() {
                out[slot] = parse_line(item);
            }
    }
    out
}

pub(super) fn lookup<T: Copy>(table: &[(&str, T)], s: &str) -> Option<T> {
    let s = s.trim().to_ascii_lowercase();
    table.iter().find(|(n, _)| *n == s || s.starts_with(n)).map(|x| x.1)
}

pub(super) fn num(v: &Value) -> Option<f32> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).map(|x| x as f32)
}

pub(super) fn parse_point(v: &Value) -> Option<[f32; 3]> {
    if let Some(a) = v.as_array() {
        let x = num(a.first()?)?;
        let y = num(a.get(1)?)?;
        let z = a.get(2).and_then(num).unwrap_or(0.0);
        return Some([x, y, z]);
    }
    if v.is_object() {
        let x = num(&v["x"])?;
        let y = num(&v["y"])?;
        let z = num(&v["z"]).unwrap_or(0.0);
        return Some([x, y, z]);
    }
    None
}

pub(super) fn parse_custom_geom(p: &Value, fallback_label: &str) -> Option<CustomGeom> {
    let raw_paths = p["paths"].as_array().or_else(|| p["points"].as_array())?;
    let mut paths: Vec<Vec<[f32; 3]>> = Vec::new();
    // paths が `[[x,y], ...]` (単一ストローク) か `[[[x,y], ...], ...]` (複数ストローク) の両方を受け付ける
    if raw_paths.first().and_then(parse_point).is_some() {
        let pts: Vec<[f32; 3]> = raw_paths.iter().filter_map(parse_point).collect();
        if pts.len() >= 2 {
            paths.push(pts);
        }
    } else {
        for st in raw_paths {
            if let Some(arr) = st.as_array() {
                let pts: Vec<[f32; 3]> = arr.iter().filter_map(parse_point).collect();
                if pts.len() >= 2 {
                    paths.push(pts);
                }
            }
        }
    }
    if paths.is_empty() {
        return None;
    }
    let label = p["label"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_label)
        .to_string();
    let symmetry = p["symmetry"].as_str().and_then(Symmetry::parse).unwrap_or_default();
    let smooth = p["smooth"].as_bool().unwrap_or(false);
    CustomGeom { label, symmetry, smooth, paths }.sanitized()
}

pub(super) fn parse_line(v: &Value) -> Option<LlmLine> {
    if !v.is_object() {
        return None;
    }
    let strings = |key: &str| -> Vec<String> {
        match &v[key] {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            Value::String(s) => s.split([',', '、']).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            _ => vec![],
        }
    };
    let emotion = v["emotion"].as_str().and_then(|s| lookup(&EMOTIONS, s));
    let intensity = num(&v["intensity"]).filter(|x| x.is_finite()).map(|x| x.clamp(0.0, 1.0));
    let person = v["person"].as_str().map(|s| match s.trim().to_ascii_lowercase().as_str() {
        "me" | "i" => Some(Person::Me),
        "you" => Some(Person::You),
        "us" | "we" => Some(Person::Us),
        _ => None,
    });
    let mut actions = Vec::new();
    for a in strings("actions").iter().filter_map(|s| lookup(&ACTIONS, s)) {
        if !actions.contains(&a) && actions.len() < 4 {
            actions.push(a);
        }
    }
    let imagery: Vec<String> = strings("imagery").into_iter().take(4).collect();
    let scene = v["scene"].as_str().and_then(SceneId::parse);
    let wire: Vec<WirePrim> = v["wire"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let raw_shape = p["shape"].as_str()?;
                    let parsed = Prim::parse(raw_shape);
                    let (shape, custom) = match parsed {
                        Some(Prim::Custom) => {
                            let cg = parse_custom_geom(p, "custom")?;
                            (Prim::Custom, Some(cg))
                        }
                        Some(known) => (known, None),
                        // 既製名に無い単語でも `paths` が添えられていれば自由図形として救済する
                        None => {
                            let cg = parse_custom_geom(p, raw_shape)?;
                            (Prim::Custom, Some(cg))
                        }
                    };
                    Some(
                        WirePrim {
                            shape,
                            x: num(&p["x"]).unwrap_or(0.0),
                            y: num(&p["y"]).unwrap_or(0.0),
                            size: num(&p["size"]).unwrap_or(0.5),
                            count: num(&p["count"]).map(|c| c.round().clamp(1.0, 12.0) as u8).unwrap_or(1),
                            motion: p["motion"].as_str().and_then(Motion::parse).unwrap_or_default(),
                            custom,
                        }
                        .clamped(),
                    )
                })
                .take(5)
                .collect()
        })
        .unwrap_or_default();
    let line = LlmLine { emotion, intensity, person, actions, imagery, scene, wire };
    (line != LlmLine::default()).then_some(line)
}

/// 辞書ベースの解析結果に LLM の結果を重ねる。LLM が答えなかった行は辞書の結果のまま残る。
/// 戻り値は LLM の結果を使えた行の数。
pub fn merge(an: &mut LyricsAnalysis, results: &[Option<LlmLine>], analyzer: &str) -> usize {
    let mut used = 0;
    for (line, r) in an.lines.iter_mut().zip(results) {
        let Some(r) = r else { continue };
        used += 1;
        if let Some(e) = r.emotion {
            line.emotion = e;
        }
        if let Some(x) = r.intensity {
            line.intensity = (0.4 * line.intensity + 0.6 * x).clamp(0.0, 1.0);
        }
        if let Some(p) = r.person {
            line.person = p;
        }
        // LLM だけが見つけた動きは、歌われる時刻が分からないので行の中ほどに置く
        let half = (0..=line.text.len() / 2).rev().find(|&i| line.text.is_char_boundary(i)).unwrap_or(0);
        let mid = word_time(&line.text, half, line.start, line.end, &line.words);
        for &a in &r.actions {
            if !line.actions.contains(&a) {
                line.actions.push(a);
                line.events.push(LineEvent { t: mid, kind: EventKind::Action(a) });
            }
        }
        // 情景の語: 歌詞の中にあれば強調表示し、辞書で引けるならモチーフにも加える
        for img in &r.imagery {
            let img = img.trim();
            if img.is_empty() {
                continue;
            }
            if let Some(pos) = line.text.find(img) {
                let end = pos + img.len();
                if !line.highlights.iter().any(|h| h.start < end && pos < h.end) {
                    line.highlights.push(Highlight { start: pos, end, kind: HighlightKind::Motif });
                }
                for h in lexicon::find(img) {
                    for tag in h.tags() {
                        if let Tag::M(m) = tag
                            && !line.motifs.contains(&m) {
                                line.motifs.push(m);
                                let t = word_time(&line.text, pos, line.start, line.end, &line.words);
                                line.events.push(LineEvent { t, kind: EventKind::Motif(m) });
                            }
                    }
                }
            }
        }
        line.highlights.sort_by_key(|h| h.start);
        line.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        line.imagery = r.imagery.clone();
        if r.scene.is_some() {
            line.scene = r.scene;
        }
        line.sketch = r.wire.clone();
    }
    if used > 0 {
        an.analyzer = analyzer.to_string();
        // 曲全体の感情: LLM が付けた行の感情を、強さで重み付けして多数決
        let mut votes: HashMap<Emotion, f32> = HashMap::new();
        for l in an.lines.iter().filter(|l| l.emotion != Emotion::Neutral) {
            *votes.entry(l.emotion).or_default() += 0.5 + l.intensity;
        }
        if let Some((e, _)) = votes.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then((a.0 as u8).cmp(&(b.0 as u8)))) {
            an.emotion = e;
        }
    }
    used
}
