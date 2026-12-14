use anyhow::{anyhow, Result};
use boa_engine::{Context as JsContext, Source};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use url::Url;

#[derive(Debug, Clone)]
pub struct CachedPlayerProgram {
    pub player_id: String,
    pub sts: Option<u64>,
    pub sig_fn_js: Option<String>,
    pub n_fn_js: Option<String>,
}

#[derive(Clone, Default)]
pub struct CipherSolver {
    cache: Arc<Mutex<HashMap<String, CachedPlayerProgram>>>,
}

impl CipherSolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_player_js(&self, player_id: &str, js_source: &str) -> CachedPlayerProgram {
        let sts = extract_sts(js_source);
        let sig_fn_js = extract_sig_function(js_source);
        let n_fn_js = extract_n_function(js_source);
        let program = CachedPlayerProgram {
            player_id: player_id.to_string(),
            sts,
            sig_fn_js,
            n_fn_js,
        };
        self.cache
            .lock()
            .expect("cipher cache poisoned")
            .insert(player_id.to_string(), program.clone());
        program
    }

    pub fn get_cached(&self, player_id: &str) -> Option<CachedPlayerProgram> {
        self.cache
            .lock()
            .expect("cipher cache poisoned")
            .get(player_id)
            .cloned()
    }

    pub fn resolve_cipher_url(
        &self,
        player_id: Option<&str>,
        signature_cipher: &str,
    ) -> Result<String> {
        let params: HashMap<String, String> =
            url::form_urlencoded::parse(signature_cipher.as_bytes())
                .into_owned()
                .collect();
        let raw_url = params
            .get("url")
            .ok_or_else(|| anyhow!("signatureCipher missing url"))?
            .clone();
        let sp = params.get("sp").map(|s| s.as_str()).unwrap_or("signature");
        let s_val = params.get("s");

        let mut url = Url::parse(&raw_url)?;
        if let Some(scrambled_sig) = s_val {
            let program = player_id.and_then(|id| self.get_cached(id));
            let sig = if let Some(sig_js) = program.as_ref().and_then(|p| p.sig_fn_js.as_deref()) {
                eval_js_transform(sig_js, "__yt_sig", scrambled_sig)?
            } else {
                scrambled_sig.to_string()
            };
            url.query_pairs_mut().append_pair(sp, &sig);
        }
        self.deobfuscate_n_param_url(player_id, url.as_str())
    }

    pub fn deobfuscate_n_param_url(
        &self,
        player_id: Option<&str>,
        raw_url: &str,
    ) -> Result<String> {
        let Some(id) = player_id else {
            return Ok(raw_url.to_string());
        };
        let Some(program) = self.get_cached(id) else {
            return Ok(raw_url.to_string());
        };
        let Some(n_js) = program.n_fn_js.as_deref() else {
            return Ok(raw_url.to_string());
        };
        let mut parsed = Url::parse(raw_url)?;
        let n_value = parsed
            .query_pairs()
            .find(|(k, _)| k == "n")
            .map(|(_, v)| v.to_string());
        let Some(n_val) = n_value else {
            return Ok(raw_url.to_string());
        };
        let solved = eval_js_transform(n_js, "__yt_n", &n_val).unwrap_or(n_val);
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| {
                if k == "n" {
                    (k.to_string(), solved.clone())
                } else {
                    (k.to_string(), v.to_string())
                }
            })
            .collect();
        parsed.query_pairs_mut().clear().extend_pairs(pairs);
        Ok(parsed.to_string())
    }
}

pub fn eval_js_transform(js_wrapper: &str, fn_name: &str, input: &str) -> Result<String> {
    let mut ctx = JsContext::default();
    ctx.runtime_limits_mut().set_loop_iteration_limit(100_000);
    ctx.runtime_limits_mut().set_recursion_limit(256);
    let escaped = serde_json::to_string(input)?;
    let script = format!("{js_wrapper}\n{fn_name}({escaped});");
    let val = ctx
        .eval(Source::from_bytes(script.as_bytes()))
        .map_err(|e| anyhow!("js eval failed: {e}"))?;
    let s = val
        .to_string(&mut ctx)
        .map_err(|e| anyhow!("js string convert failed: {e}"))?
        .to_std_string_escaped();
    Ok(s)
}

fn extract_balanced_block(src: &str, open_brace_idx: usize) -> Option<&str> {
    let bytes = src.as_bytes();
    if bytes.get(open_brace_idx) != Some(&b'{') {
        return None;
    }
    let mut i = open_brace_idx;
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' | b'`' => quote = Some(b),
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(&src[open_brace_idx + 1..i]);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

pub fn extract_sts(js: &str) -> Option<u64> {
    let re = Regex::new(r"(?:signatureTimestamp|sts)\s*[:=]\s*(\d{5})").ok()?;
    re.captures(js)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u64>().ok())
}

fn extract_sig_function(js: &str) -> Option<String> {
    // Classic YouTube signature decipher extraction:
    // a.set("alr","yes");c&&(c=FUNC(decodeURIComponent(c)))
    let name_re =
        Regex::new(r#"\b[cs]\s*&&\s*[adf]\.set\([^,]+,\s*encodeURIComponent\(([a-zA-Z0-9$]+)\("#)
            .ok()?;
    let fn_name = name_re
        .captures(js)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .or_else(|| {
            let alt = Regex::new(r#"\bm=([a-zA-Z0-9$]{2,})\(decodeURIComponent\(h\.s\)\)"#).ok()?;
            alt.captures(js).and_then(|c| c.get(1)).map(|m| m.as_str())
        })?;

    let fn_hdr_re = Regex::new(&format!(
        r#"(?:function\s+{0}|(?:var|let|const)\s+{0}\s*=\s*function)\s*\(([^)]+)\)\s*\{{"#,
        regex::escape(fn_name)
    ))
    .ok()?;
    let cap = fn_hdr_re.captures(js)?;
    let arg = cap.get(1)?.as_str();
    let open_brace = cap.get(0)?.end().saturating_sub(1);
    let body = extract_balanced_block(js, open_brace)?;

    // Find helper object used inside body (e.g. `Xx.ab(a, 3)`)
    let helper_re = Regex::new(r"([a-zA-Z0-9$]{2,})\.[a-zA-Z0-9$]+\(").ok()?;
    let helper_block = if let Some(hcap) = helper_re.captures(body) {
        let hname = hcap.get(1)?.as_str();
        let h_hdr_re = Regex::new(&format!(r#"var\s+{0}\s*=\s*\{{"#, regex::escape(hname))).ok()?;
        if let Some(hm) = h_hdr_re.find(js) {
            let h_open = hm.end().saturating_sub(1);
            if let Some(h_body) = extract_balanced_block(js, h_open) {
                format!("var {hname} = {{{h_body}}};")
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    Some(format!(
        "{helper_block}\nfunction __yt_sig({arg}) {{ {body} }}"
    ))
}

fn extract_n_function(js: &str) -> Option<String> {
    let re = Regex::new(r#"\.get\("n"\)\)&&\(b=([a-zA-Z0-9$]+)(?:\[(\d+)\])?\(b\)"#).ok()?;
    let cap = re.captures(js)?;
    let ident = cap.get(1)?.as_str();
    let fn_name = if let Some(idx_m) = cap.get(2) {
        let idx: usize = idx_m.as_str().parse().ok()?;
        let arr_re = Regex::new(&format!(
            r#"var\s+{}\s*=\s*\[([^\]]+)\]"#,
            regex::escape(ident)
        ))
        .ok()?;
        let items = arr_re.captures(js)?.get(1)?.as_str();
        items.split(',').nth(idx)?.trim().to_string()
    } else {
        ident.to_string()
    };

    let def_re = Regex::new(&format!(
        r#"(?:function\s+{0}|(?:var|let|const)\s+{0}\s*=\s*function)\s*\(([^)]+)\)\s*\{{"#,
        regex::escape(&fn_name)
    ))
    .ok()?;
    let fcap = def_re.captures(js)?;
    let arg = fcap.get(1)?.as_str();
    let open_brace = fcap.get(0)?.end().saturating_sub(1);
    let body = extract_balanced_block(js, open_brace)?;
    Some(format!("function __yt_n({arg}) {{ {body} }}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boa_eval_and_cipher_decode_works() {
        let mock_js = r#"
            var signatureTimestamp: 20123;
            var Ab = {
                rv: function(a) { a.reverse(); },
                sp: function(a, b) { a.splice(0, b); }
            };
            var deSig = function(a) { a = a.split(""); Ab.rv(a); Ab.sp(a, 1); return a.join(""); };
            c&&f.set("alr",encodeURIComponent(deSig(decodeURIComponent(c))));
            function solveN(a) { return a + "_ok"; }
            .get("n"))&&(b=solveN(b))
        "#;
        let solver = CipherSolver::new();
        let prog = solver.load_player_js("test_p1", mock_js);
        assert_eq!(prog.sts, Some(20123));
        assert!(prog.sig_fn_js.is_some());
        assert!(prog.n_fn_js.is_some());

        let cipher = "s=12345&sp=sig&url=https%3A%2F%2Fexample.com%2Fvideoplayback%3Fn%3Dabc";
        let resolved = solver.resolve_cipher_url(Some("test_p1"), cipher).unwrap();
        assert!(resolved.contains("sig=4321"));
        assert!(resolved.contains("n=abc_ok"));
    }
}
