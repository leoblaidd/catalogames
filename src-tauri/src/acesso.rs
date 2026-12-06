// Catalogames — acesso pelo celular/tablet.
// Quando ligado nas Configurações, o app do PC abre um servidorzinho na rede de casa.
// O celular abre o link (ou lê o QR code) e usa a mesma interface, adaptada pra tela pequena.
// Tudo que é feito no celular grava direto nos dados do PC (e o PC atualiza a tela sozinho).
// Segurança: só funciona na rede local e só com o link que tem a chave (token).

use serde_json::{json, Value};
use std::{
    hash::{BuildHasher, Hasher},
    io::Read,
    net::UdpSocket,
    sync::{atomic::Ordering, Arc},
};
use tauri::{AppHandle, Emitter};
use tiny_http::{Header, Request, Response, Server};

const PORTA_PADRAO: u16 = 4417;
const PAGINA: &str = include_str!("../../app/index.html");
const IDIOMAS: &str = include_str!("../../app/idiomas.js");
const PONTE_WEB: &str = include_str!("ponte-web.js");
const ICONE: &[u8] = include_bytes!("../icons/icon.png");

pub struct Servidor {
    srv: Arc<Server>,
    pub porta: u16,
}

/* ---------- liga / desliga ---------- */
pub fn conferir(app: &AppHandle, ligar: bool) {
    let st = crate::estado(app);
    let mut s = st.servidor.lock().unwrap();
    match (ligar, s.is_some()) {
        (true, false) => {
            if let Some(novo) = iniciar(app) {
                *s = Some(novo);
            }
        }
        (false, true) => {
            if let Some(v) = s.take() {
                v.srv.unblock(); // a thread do servidor termina sozinha
            }
        }
        _ => {}
    }
}

fn token(app: &AppHandle) -> String {
    let st = crate::estado(app);
    let atual = st.config.lock().unwrap().get("acessoToken").and_then(Value::as_str).map(String::from);
    if let Some(t) = atual.filter(|t| t.len() >= 16) {
        return t;
    }
    // chave nova, aleatória (o RandomState usa números aleatórios do sistema)
    let mut t = String::new();
    for i in 0..3u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0));
        t.push_str(&format!("{:016x}", h.finish()));
    }
    let t = t[..32].to_string();
    if let Some(o) = st.config.lock().unwrap().as_object_mut() {
        o.insert("acessoToken".into(), json!(t));
    }
    let _ = crate::gravar_config(app);
    t
}

fn iniciar(app: &AppHandle) -> Option<Servidor> {
    let _ = token(app); // garante que existe
    let base = crate::estado(app).config.lock().unwrap().get("acessoPorta").and_then(Value::as_u64).map(|p| p as u16).unwrap_or(PORTA_PADRAO);
    for porta in base..base + 12 {
        if let Ok(srv) = Server::http(("0.0.0.0", porta)) {
            let srv = Arc::new(srv);
            let (s2, a2) = (srv.clone(), app.clone());
            std::thread::spawn(move || {
                for rq in s2.incoming_requests() {
                    let a = a2.clone();
                    std::thread::spawn(move || tratar(&a, rq));
                }
            });
            return Some(Servidor { srv, porta });
        }
    }
    None
}

/* IP do PC na rede de casa (não manda nada pela internet: só pergunta ao sistema qual placa de rede seria usada) */
fn ip_local() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

#[tauri::command]
pub fn acesso_info(app: AppHandle) -> Value {
    let porta = crate::estado(&app).servidor.lock().unwrap().as_ref().map(|s| s.porta);
    let ligado = crate::estado(&app).config.lock().unwrap().get("acessoCelular").and_then(Value::as_bool).unwrap_or(false);
    let Some(porta) = porta else {
        return json!({ "ativo": false, "erro": ligado });
    };
    let url = format!("http://{}:{}/?t={}", ip_local(), porta, token(&app));
    let qr = qrcode::QrCode::new(url.as_bytes())
        .map(|c| c.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).quiet_zone(true).dark_color(qrcode::render::svg::Color("#111111")).light_color(qrcode::render::svg::Color("#ffffff")).build())
        .unwrap_or_default();
    json!({ "ativo": true, "url": url, "qr": qr, "porta": porta })
}

/* ---------- respostas ---------- */
fn hdr(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()
}
fn responder(rq: Request, status: u16, tipo: &str, corpo: Vec<u8>, extra: &[(&str, String)]) {
    let mut r = Response::from_data(corpo).with_status_code(status).with_header(hdr("Content-Type", tipo)).with_header(hdr("X-Content-Type-Options", "nosniff"));
    for (k, v) in extra {
        r = r.with_header(hdr(k, v));
    }
    let _ = rq.respond(r);
}
fn responder_json(rq: Request, v: Value) {
    responder(rq, 200, "application/json; charset=utf-8", v.to_string().into_bytes(), &[("Cache-Control", "no-store".into())]);
}
fn mime_de(nome: &str) -> &'static str {
    match nome.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}
fn pagina_bloqueada(app: &AppHandle) -> Vec<u8> {
    let msg = crate::tx(
        app,
        "Abra o link (ou leia o QR code) que aparece no Catalogames do PC, em Configurações → Celular e tablet.",
        "Open the link (or scan the QR code) shown in Catalogames on your PC, under Settings → Phone and tablet.",
        "Abre el enlace (o escanea el código QR) que aparece en Catalogames en el PC, en Ajustes → Celular y tablet.",
    );
    format!("<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>Catalogames</title><body style='font-family:system-ui;background:#0d1016;color:#e6e9ef;display:grid;place-items:center;min-height:90vh;text-align:center;padding:24px'><div><h2>Catalogames</h2><p>{msg}</p></div>").into_bytes()
}

/* página do celular: a mesma interface do PC, com a ponte pela rede no lugar da ponte do Tauri */
fn pagina(app: &AppHandle) -> Vec<u8> {
    let mut cfg = crate::estado(app).config.lock().unwrap().clone();
    if let Some(o) = cfg.as_object_mut() {
        o.remove("sgdbKey"); // a busca de capas passa pelo PC, a chave não precisa ir pro celular
        o.remove("acessoToken");
    }
    let cfg = cfg.to_string().replace("</", "<\\/");
    let inj = format!(
        "<meta name=\"theme-color\" content=\"#0d1016\"><meta name=\"mobile-web-app-capable\" content=\"yes\"><meta name=\"apple-mobile-web-app-capable\" content=\"yes\">\
<meta name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\"><link rel=\"icon\" href=\"/icone.png\"><link rel=\"apple-touch-icon\" href=\"/icone.png\">\
<script>window.__CG_MOVEL__=true;window.__CG_CONFIG__={cfg};window.__CG_SYS_LANGS__=[];</script><script>{PONTE_WEB}</script>"
    );
    PAGINA
        .replacen("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">", "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">", 1)
        .replacen("<head>", &format!("<head>{inj}"), 1)
        .into_bytes()
}

fn tratar(app: &AppHandle, mut rq: Request) {
    let url = rq.url().to_string();
    let (caminho, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let caminho = caminho.to_string();
    let param = |k: &str| query.split('&').find_map(|p| p.split_once('=').filter(|(a, _)| *a == k).map(|(_, b)| crate::pct_decode(b)));
    let cookie = rq.headers().iter().find(|h| h.field.equiv("Cookie")).map(|h| h.value.as_str().to_string()).unwrap_or_default();
    let do_cookie = cookie.split(';').find_map(|c| c.trim().strip_prefix("cg_t=").map(String::from));
    let certo = token(app);
    let via_link = param("t");
    let ok = via_link.as_deref() == Some(certo.as_str()) || do_cookie.as_deref() == Some(certo.as_str());

    match caminho.as_str() {
        "/idiomas.js" => return responder(rq, 200, "text/javascript; charset=utf-8", IDIOMAS.as_bytes().to_vec(), &[]),
        "/icone.png" => return responder(rq, 200, "image/png", ICONE.to_vec(), &[("Cache-Control", "max-age=86400".into())]),
        "/manifest.json" => {
            let m = json!({ "name": "Catalogames", "short_name": "Catalogames", "start_url": "/", "display": "standalone", "background_color": "#0d1016", "theme_color": "#0d1016", "icons": [{ "src": "/icone.png", "sizes": "512x512", "type": "image/png" }] });
            return responder(rq, 200, "application/manifest+json", m.to_string().into_bytes(), &[]);
        }
        _ => {}
    }
    if !ok {
        return responder(rq, 401, "text/html; charset=utf-8", pagina_bloqueada(app), &[]);
    }
    if caminho == "/" || caminho == "/index.html" {
        // guarda a chave num cookie: o resto (capas, dados) usa ele
        let ck = format!("cg_t={certo}; Path=/; Max-Age=31536000; SameSite=Strict; HttpOnly");
        return responder(rq, 200, "text/html; charset=utf-8", pagina(app), &[("Set-Cookie", ck), ("Cache-Control", "no-store".into())]);
    }
    if let Some(nome) = caminho.strip_prefix("/capas/") {
        let b = crate::ler_capa(app, &crate::pct_decode(nome));
        return if b.is_empty() {
            responder(rq, 404, "text/plain", Vec::new(), &[])
        } else {
            responder(rq, 200, mime_de(nome), b, &[("Cache-Control", "max-age=86400".into())])
        };
    }
    let Some(cmd) = caminho.strip_prefix("/api/").map(String::from) else {
        return responder(rq, 404, "text/plain", b"404".to_vec(), &[]);
    };
    let nome_capa = rq.headers().iter().find(|h| h.field.equiv("x-nome")).map(|h| crate::pct_decode(h.value.as_str())).unwrap_or_default();
    let mut corpo = Vec::new();
    let _ = rq.as_reader().take(40 * 1024 * 1024).read_to_end(&mut corpo);
    let a: Value = if cmd == "cover_write" { json!({}) } else { serde_json::from_slice(&corpo).unwrap_or_else(|_| json!({})) };
    let s = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();

    match cmd.as_str() {
        "info" => responder_json(rq, crate::info(app.clone())),
        "versao" => responder_json(rq, json!({ "v": crate::estado(app).versao.load(Ordering::SeqCst) })),
        "load" => match crate::load(app.clone()) {
            Ok(t) => responder_json(rq, json!({ "texto": t })),
            Err(e) => responder(rq, 500, "application/json", json!({ "erro": e }).to_string().into_bytes(), &[]),
        },
        "save" => match crate::save(app.clone(), s("json")) {
            Ok(_) => {
                let _ = app.emit("dados-mudaram", ()); // o PC recarrega a tela
                responder_json(rq, json!({ "ok": true, "v": crate::estado(app).versao.load(Ordering::SeqCst) }))
            }
            Err(e) => responder(rq, 500, "application/json", json!({ "erro": e }).to_string().into_bytes(), &[]),
        },
        "cover_write" => match crate::gravar_capa(app, &nome_capa, &corpo) {
            Ok(n) => responder(rq, 200, "text/plain; charset=utf-8", n.into_bytes(), &[]),
            Err(e) => responder(rq, 400, "text/plain; charset=utf-8", e.into_bytes(), &[]),
        },
        "cover_read" => responder(rq, 200, "application/octet-stream", crate::ler_capa(app, &s("name")), &[]),
        "cover_remove" => {
            crate::cover_remove(app.clone(), s("name"));
            responder_json(rq, json!({ "ok": true }))
        }
        "cover_url" => {
            let n = crate::safe_name(&s("name"));
            let existe = !n.is_empty() && crate::capas(app).join(&n).exists();
            responder_json(rq, json!({ "url": if existe { Value::String(format!("/capas/{n}")) } else { Value::Null } }))
        }
        // do celular só vem a lista de gêneros (tema, cor e idioma ficam guardados no próprio celular)
        "config_merge" => {
            if let Some(g) = a.get("generos").filter(|g| g.is_array()) {
                if let Some(o) = crate::estado(app).config.lock().unwrap().as_object_mut() {
                    o.insert("generos".into(), g.clone());
                }
                let _ = crate::gravar_config(app);
                let _ = app.emit("config-mudou", json!({ "generos": g }));
            }
            responder_json(rq, json!({ "ok": true }))
        }
        "sgdb_search" => responder_json(rq, crate::sgdb_search(app.clone(), s("termo"))),
        "sgdb_grids" => responder_json(rq, crate::sgdb_grids(app.clone(), s("gameId"), a.get("page").and_then(Value::as_i64).unwrap_or(0), s("estilo"), s("tipo"))),
        "fetch_image" => responder(rq, 200, "application/octet-stream", crate::baixar_imagem(&s("url")), &[]),
        _ => responder(rq, 404, "application/json", b"{}".to_vec(), &[]),
    }
}
