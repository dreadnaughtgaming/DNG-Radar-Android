use crate::{
    model::{Config, Marker, Shared, State, now},
    wire,
};
use axum::{
    Json, Router,
    extract::{
        State as AS,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};
const RADARS: &str = "/signalk/v2/api/vessels/self/radars";
fn auth(s: &Shared, h: &HeaderMap) -> bool {
    let c = s.config.lock().unwrap();
    let e = format!("Bearer {}", c.key);
    let g = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    g.len() == e.len() && g.bytes().zip(e.bytes()).fold(0u8, |v, (a, b)| v | (a ^ b)) == 0
}
pub fn maintenance_password_matches(p: &str) -> bool {
    p == "DNG"
}
fn admin(h: &HeaderMap) -> bool {
    h.get("x-dng-password")
        .and_then(|v| v.to_str().ok())
        .is_some_and(maintenance_password_matches)
}
async fn state(AS(s): AS<Arc<Shared>>, h: HeaderMap) -> Response {
    if !auth(&s, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(s.snapshot()).into_response()
}
async fn logs(AS(s): AS<Arc<Shared>>, h: HeaderMap) -> Response {
    if !auth(&s, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !admin(&h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    Json(crate::diagnostics::channels(&s)).into_response()
}
async fn diagnostics(AS(s): AS<Arc<Shared>>, h: HeaderMap) -> Response {
    if !auth(&s, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !admin(&h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    Json(crate::diagnostics::snapshot(&s)).into_response()
}
async fn config(AS(s): AS<Arc<Shared>>, h: HeaderMap, Json(c): Json<Config>) -> Response {
    if !auth(&s, &h) || !admin(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Err(e) = c.validate() {
        return (StatusCode::BAD_REQUEST, e.to_string()).into_response();
    }
    if s.commands
        .try_send(json!({"kind":"config","config":c}))
        .is_err()
    {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    StatusCode::ACCEPTED.into_response()
}
fn valid(v: &Value) -> bool {
    match v["kind"].as_str() {
        Some("control") => {
            let k = v["id"].as_str().unwrap_or("");
            !k.is_empty()
                && k.len() <= 128
                && k.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                && v["value"].is_object()
                && (k != "power" || matches!(v["value"]["value"].as_i64(), Some(1 | 2)))
        }
        Some("acquire" | "demo_position") => {
            v["latitude"].as_f64().is_some_and(|v| v.abs() <= 90.)
                && v["longitude"].as_f64().is_some_and(|v| v.abs() <= 180.)
        }
        Some("marker") => serde_json::from_value::<Marker>(v["marker"].clone()).is_ok_and(|m| {
            m.lat.abs() <= 90.
                && m.lon.abs() <= 180.
                && m.id.len() <= 128
                && m.label.len() <= 128
                && m.classification.len() <= 64
        }),
        Some("mayara_restart" | "alert_ack_all") => true,
        Some("safety_arm") => v["enabled"].is_boolean(),
        Some("marker_bind") => ["marker_id", "track_id"].iter().all(|k| {
            v[*k]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
        }),
        Some("alert_ack") => v["id"].as_str().is_some_and(|s| s.len() <= 160),
        Some("fusion_split" | "fusion_reset") => v["radar_id"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 128),
        Some("fusion_link") => {
            v["radar_id"]
                .as_str()
                .is_some_and(|s| !s.is_empty() && s.len() <= 128)
                && v["ais_id"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 160)
        }
        _ => false,
    }
}
fn maintenance_command(v: &Value) -> bool {
    v["kind"] == "mayara_restart"
        || (v["kind"] == "control"
            && !matches!(
                v["id"].as_str(),
                Some("range" | "mode" | "power" | "gain" | "sea" | "rain")
            ))
}
fn check_operational_control(s: &Shared, v: &Value) -> anyhow::Result<()> {
    if v["kind"] == "demo_position" {
        anyhow::ensure!(
            s.config.lock().unwrap().demo,
            "Manual position is available only in demo mode"
        );
    }
    if v["kind"] != "control" {
        return Ok(());
    }
    let snapshot = s.snapshot();
    let id = v["antenna_id"].as_str().unwrap_or("");
    anyhow::ensure!(
        !id.is_empty() || snapshot.radars.len() <= 1,
        "Select a radar source"
    );
    let view = snapshot.view(if id.is_empty() {
        &snapshot.radar_id
    } else {
        id
    });
    crate::radar_controls::check(&view, v["id"].as_str().unwrap_or(""), &v["value"])
}
async fn command(AS(s): AS<Arc<Shared>>, h: HeaderMap, Json(v): Json<Value>) -> Response {
    if !auth(&s, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !valid(&v) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if maintenance_command(&v) && !admin(&h) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(e) = check_operational_control(&s, &v) {
        return (StatusCode::BAD_REQUEST, e.to_string()).into_response();
    }
    if s.commands.try_send(v).is_err() {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    }
    StatusCode::ACCEPTED.into_response()
}
async fn upgrade(AS(s): AS<Arc<Shared>>, h: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !auth(&s, &h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if h.get("x-dng-protocol").and_then(|v| v.to_str().ok()) != Some("DNG-RUST/3") {
        return (
            StatusCode::UPGRADE_REQUIRED,
            "Install matching DNG versions on all stations",
        )
            .into_response();
    }
    ws.max_message_size(4 * 1024 * 1024)
        .on_upgrade(move |ws| stream(ws, s))
        .into_response()
}
async fn stream(mut ws: WebSocket, s: Arc<Shared>) {
    let mut rx = s.video.subscribe();
    let mut timer = tokio::time::interval(Duration::from_millis(250));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {b=rx.recv()=>match b{Ok(b)=>{if !matches!(tokio::time::timeout(Duration::from_millis(150),ws.send(Message::Binary(b.into()))).await,Ok(Ok(()))){break}},Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,Err(_)=>break},_=timer.tick()=>{let text=json!({"type":"state","state":s.snapshot()}).to_string();if !matches!(tokio::time::timeout(Duration::from_millis(150),ws.send(Message::Text(text.into()))).await,Ok(Ok(()))){break}},msg=ws.recv()=>if matches!(msg,None|Some(Err(_))|Some(Ok(Message::Close(_)))){break}}
    }
}
async fn get_config(AS(s): AS<Arc<Shared>>, h: HeaderMap) -> Response {
    if !auth(&s, &h) || !admin(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(s.config.lock().unwrap().clone()).into_response()
}
pub async fn serve(s: Arc<Shared>) -> anyhow::Result<()> {
    let addr = crate::platform::listen_address(
        &s.config.lock().unwrap().listen,
        crate::platform::is_android(),
    );
    let app = Router::new()
        .route("/api/state", get(state))
        .route("/api/stream", get(upgrade))
        .route("/api/command", post(command))
        .route("/api/config", get(get_config).post(config))
        .route("/api/logs", get(logs))
        .route("/api/diagnostics", get(diagnostics))
        .with_state(s.clone());
    let l = tokio::net::TcpListener::bind(&addr).await?;
    s.log("Server", format!("Listening on {addr}"));
    axum::serve(l, app).await?;
    Ok(())
}
pub fn bridge_message(n: &crate::model::Own) -> Value {
    let time = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let estimated = n.status != "GPS";
    let position = if n.age <= 120. {
        if let (Some(a), Some(b)) = (n.lat, n.lon) {
            json!({"latitude":a,"longitude":b})
        } else {
            Value::Null
        }
    } else {
        Value::Null
    };
    let mut updates = vec![];
    for (label, values, estimated) in [
        (
            if estimated {
                "dr_position"
            } else {
                "measured_position"
            },
            vec![json!({"path":"navigation.position","value":position})],
            estimated,
        ),
        (
            if n.estimated_heading {
                "orientation_estimate"
            } else {
                "measured_heading"
            },
            vec![
                json!({"path":"navigation.headingTrue","value":n.orientation.map(f64::to_radians)}),
            ],
            n.estimated_heading,
        ),
        (
            "ground_motion",
            vec![
                json!({"path":"navigation.speedOverGround","value":n.speed}),
                json!({"path":"navigation.courseOverGroundTrue","value":n.course.map(f64::to_radians)}),
            ],
            estimated,
        ),
        (
            "quality",
            vec![
                json!({"path":"navigation.dng.positionMode","value":n.status}),
                json!({"path":"navigation.dng.headingEstimated","value":n.estimated_heading}),
            ],
            estimated,
        ),
    ] {
        updates.push(json!({"$source":format!("DNG.bridge.{label}"),"source":{"label":format!("DNG.bridge.{label}"),"type":"DNG","estimated":estimated},"timestamp":time,"values":values}));
    }
    json!({"context":"vessels.urn:mrn:signalk:uuid:dng-rust","updates":updates})
}
pub async fn bridge(s: Arc<Shared>) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:8766").await?;
    loop {
        let (stream, _) = l.accept().await?;
        let s = s.clone();
        tokio::spawn(async move {
            let (read, mut write) = stream.into_split();
            let mut lines = tokio::io::BufReader::new(read).lines();
            let hello=json!({"name":"DNG navigation bridge","version":"1.7.0","self":"vessels.urn:mrn:signalk:uuid:dng-rust"}).to_string()+"\r\n";
            if write.write_all(hello.as_bytes()).await.is_err() {
                return;
            }
            s.log("Navigation bridge", "Mayara/navigation consumer connected");
            let mut timer = tokio::time::interval(Duration::from_millis(500));
            loop {
                tokio::select! {_=timer.tick()=>{let n=s.nav.lock().unwrap().snapshot(now());let text=bridge_message(&n).to_string()+"\r\n";if !matches!(tokio::time::timeout(Duration::from_secs(2),write.write_all(text.as_bytes())).await,Ok(Ok(()))){break}},line=lines.next_line()=>if !matches!(line,Ok(Some(_))){break}}
            }
        });
    }
}
struct Managed {
    child: Option<Child>,
    s: Arc<Shared>,
}
impl Managed {
    fn apply(&mut self, c: &Config, restart: bool) -> anyhow::Result<()> {
        if restart || !c.managed {
            self.stop()
        }
        if !c.managed {
            return Ok(());
        }
        if let Some(child) = &mut self.child
            && child.try_wait()?.is_none()
        {
            return Ok(());
        }
        let u = reqwest::Url::parse(&c.mayara_url)?;
        anyhow::ensure!(
            matches!(u.host_str(), Some("localhost" | "127.0.0.1")) && u.scheme() == "http",
            "Embedded Mayara needs a loopback HTTP URL"
        );
        let port = u.port().unwrap_or(6502);
        anyhow::ensure!(
            std::net::TcpStream::connect_timeout(
                &format!("127.0.0.1:{port}").parse()?,
                Duration::from_millis(200)
            )
            .is_err(),
            "Mayara port is in use; DNG will not kill an external process"
        );
        let mut cmd = Command::new(crate::assets::mayara()?);
        cmd.args([
            "--brand",
            "navico",
            "--targets",
            "arpa",
            "-p",
            &port.to_string(),
            "--parent",
            &std::process::id().to_string(),
            "--no-mdns",
            "-n",
            "tcp:127.0.0.1:8766",
        ]);
        if !c.interface.trim().is_empty() {
            cmd.args(["-i", c.interface.trim()]);
        }
        if let Some(home) = crate::platform::data_dir() {
            // Android has no HOME; Mayara keeps its settings under it.
            cmd.env("HOME", home);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd.spawn()?;
        let s = self.s.clone();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                for l in BufReader::new(stdout).lines().map_while(Result::ok) {
                    s.log("Mayara stdout", l);
                }
            });
        }
        let s = self.s.clone();
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                for l in BufReader::new(stderr).lines().map_while(Result::ok) {
                    s.log("Mayara stderr", l);
                }
            });
        }
        self.s.log(
            "Server",
            format!("Started hidden Mayara PID {}", child.id()),
        );
        self.child = Some(child);
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}
impl Drop for Managed {
    fn drop(&mut self) {
        self.stop()
    }
}
fn wsurl(base: &str, path: &str) -> anyhow::Result<String> {
    let mut u = reqwest::Url::parse(&format!("{}{path}", base.trim_end_matches('/')))?;
    let scheme = if u.scheme() == "https" { "wss" } else { "ws" };
    u.set_scheme(scheme)
        .map_err(|_| anyhow::anyhow!("Invalid WebSocket URL"))?;
    Ok(u.to_string())
}
async fn fetch(http: &reqwest::Client, url: String) -> anyhow::Result<Value> {
    Ok(http
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}
struct RadarTask {
    source: tokio::task::JoinHandle<()>,
    relay: tokio::task::JoinHandle<()>,
}
impl Drop for RadarTask {
    fn drop(&mut self) {
        self.source.abort();
        self.relay.abort();
    }
}
async fn source(s: Arc<Shared>, c: Config) {
    s.radars.lock().unwrap().clear();
    if c.demo {
        demo(s).await;
        return;
    }
    s.state.lock().unwrap().demo_position = None;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let mut tasks = std::collections::BTreeMap::<String, RadarTask>::new();
    loop {
        match fetch(
            &http,
            format!("{}{}", c.mayara_url.trim_end_matches('/'), RADARS),
        )
        .await
        {
            Ok(v) => {
                if let Some(radars) = v.get("radars").unwrap_or(&v).as_object() {
                    let wanted: std::collections::BTreeSet<String> = radars
                        .keys()
                        .filter(|id| !id.is_empty() && id.len() <= 128)
                        .take(8)
                        .cloned()
                        .collect();
                    tasks.retain(|id, _| wanted.contains(id));
                    s.radars.lock().unwrap().retain(|id, _| wanted.contains(id));
                    for id in wanted {
                        if tasks.contains_key(&id) {
                            continue;
                        }
                        let mut config = c.clone();
                        config.radar_id = id.clone();
                        let child = Shared::child(&s, config.clone());
                        child.state.lock().unwrap().radar_id = id.clone();
                        let mut video = child.video.subscribe();
                        let parent = s.clone();
                        let tag = id.clone();
                        let relay = tokio::spawn(async move {
                            loop {
                                match video.recv().await {
                                    Ok(b) => {
                                        if let Ok(b) = wire::tagged(&tag, &b) {
                                            let _ = parent.video.send(b);
                                        }
                                    }
                                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                        continue;
                                    }
                                    Err(_) => break,
                                }
                            }
                        });
                        s.radars.lock().unwrap().insert(id.clone(), child.clone());
                        let parent = s.clone();
                        let tag = id.clone();
                        let source = tokio::spawn(async move {
                            loop {
                                let result = session(child.clone(), &config).await;
                                child.state.lock().unwrap().online = false;
                                let text = format!(
                                    "Radar {tag}: {}",
                                    result
                                        .err()
                                        .map(|e| e.to_string())
                                        .unwrap_or_else(|| "Disconnected".into())
                                );
                                child.status(&text);
                                parent.log("Radar connections", text);
                                tokio::time::sleep(Duration::from_secs(2)).await;
                            }
                        });
                        s.log("Radar connections", format!("Discovered antenna {id}"));
                        tasks.insert(id, RadarTask { source, relay });
                    }
                    s.status(format!("{} radar antenna(s) discovered", tasks.len()));
                } else {
                    s.status("Invalid Mayara radar list");
                }
            }
            Err(e) => s.status(format!("Mayara discovery: {e}")),
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}
async fn session(s: Arc<Shared>, c: &Config) -> anyhow::Result<()> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?;
    let base = c.mayara_url.trim_end_matches('/');
    let v = fetch(&http, format!("{base}{RADARS}")).await?;
    let radars = v
        .get("radars")
        .unwrap_or(&v)
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Invalid radar list"))?;
    let id = if c.radar_id.is_empty() {
        anyhow::ensure!(
            radars.len() == 1,
            "{} radars found; select a Radar ID",
            radars.len()
        );
        radars.keys().next().unwrap().clone()
    } else {
        c.radar_id.clone()
    };
    anyhow::ensure!(radars.contains_key(&id), "Radar ID not found");
    let path = format!("{RADARS}/{id}");
    let caps = fetch(&http, format!("{base}{path}/capabilities")).await?;
    let controls = fetch(&http, format!("{base}{path}/controls")).await?;
    let n = caps["spokesPerRevolution"]
        .as_u64()
        .unwrap_or(2048)
        .clamp(1, 65535) as u16;
    {
        let mut state = s.state.lock().unwrap();
        state.radar_id = id.clone();
        state.caps = crate::radar_controls::annotate(caps, &radars[&id]);
        state.controls = controls;
        state.online = true;
        state.radar_epoch = rand::random::<u64>();
        state.tracks.clear();
        state.radar = radars[&id]["name"].as_str().unwrap_or(&id).into();
    }
    s.status(format!("Connected to Mayara • {id}"));
    let (mut video, _) =
        tokio_tungstenite::connect_async(wsurl(base, &format!("{path}/spokes"))?).await?;
    let (mut state, _) = tokio_tungstenite::connect_async(wsurl(
        base,
        "/signalk/v1/stream?subscribe=all&sendCachedValues=true",
    )?)
    .await?;
    // Keep reading spokes while Mayara refreshes controls and late-discovered capabilities.
    let refresh = async {
        let mut rounds = 0u8;
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if let Ok(value) = fetch(&http, format!("{base}{path}/controls")).await
                && value.is_object()
            {
                s.state.lock().unwrap().controls = value;
            }
            if rounds == 0
                && let Ok(value) = fetch(&http, format!("{base}{path}/capabilities")).await
                && value.is_object()
            {
                s.state.lock().unwrap().caps = crate::radar_controls::annotate(value, &radars[&id]);
            }
            rounds = (rounds + 1) % 5;
        }
    };
    tokio::pin!(refresh);
    loop {
        tokio::select! {m=video.next()=>{let Some(m)=m else{anyhow::bail!("Video disconnected")};if let tokio_tungstenite::tungstenite::Message::Binary(b)=m?{let own=s.nav.lock().unwrap().snapshot(now());for mut spoke in wire::mayara(&b,n)?{if own.estimated_heading{spoke.bearing=None;}else if spoke.bearing.is_none(){spoke.bearing=own.orientation.map(|h|(spoke.angle as f64*360./spoke.spokes as f64+h).rem_euclid(360.)as f32);}let _=s.video.send(spoke.pack());s.state.lock().unwrap().last_video=now();}}},m=state.next()=>{let Some(m)=m else{anyhow::bail!("State disconnected")};if let tokio_tungstenite::tungstenite::Message::Text(t)=m?{if let Ok(v)=serde_json::from_str(&t){delta(&s,&id,&v)}}},_=&mut refresh=>unreachable!()}
    }
}
fn admit_signalk(
    s: &Shared,
    id: &str,
    own: bool,
    context: &str,
    path: &str,
    value: &Value,
    stamp: f64,
    update: &Value,
) -> bool {
    use crate::quality::Sample;
    let mut samples = vec![];
    let source = if own && path.starts_with(&format!("radars.{id}.targets.")) {
        if value.is_null() {
            return true;
        }
        if value["position"].get("bearing").is_some() {
            samples.push(Sample::scalar(
                "bearing.degrees",
                value["position"]["bearing"]
                    .as_f64()
                    .unwrap_or(f64::NAN)
                    .to_degrees(),
                "° true",
            ));
        }
        if value["position"].get("distance").is_some() {
            samples.push(Sample::scalar(
                "distance.meters",
                value["position"]["distance"].as_f64().unwrap_or(f64::NAN),
                "m",
            ));
        }
        if value["position"].get("latitude").is_some()
            || value["position"].get("longitude").is_some()
        {
            samples.push(Sample::position(
                value["position"]["latitude"].as_f64().unwrap_or(f64::NAN),
                value["position"]["longitude"].as_f64().unwrap_or(f64::NAN),
            ));
        }
        if samples.is_empty() {
            samples.push(Sample::position(f64::NAN, f64::NAN));
        }
        if !value["motion"].is_null() {
            samples.push(Sample::scalar(
                "speed.knots",
                value["motion"]["speed"].as_f64().unwrap_or(f64::NAN) / 0.514444,
                "kn",
            ));
            samples.push(Sample::scalar(
                "course.degrees",
                value["motion"]["course"]
                    .as_f64()
                    .unwrap_or(f64::NAN)
                    .to_degrees(),
                "° true",
            ));
        }
        format!("radar:{id}/track/{}", path.rsplit('.').next().unwrap_or(""))
    } else if path.starts_with("navigation.") {
        match path {
            "navigation.position" => samples.push(Sample::position(
                value["latitude"].as_f64().unwrap_or(f64::NAN),
                value["longitude"].as_f64().unwrap_or(f64::NAN),
            )),
            "navigation.speedOverGround" => samples.push(Sample::scalar(
                "speed.knots",
                value.as_f64().unwrap_or(f64::NAN) / 0.514444,
                "kn",
            )),
            "navigation.courseOverGroundTrue" => samples.push(Sample::scalar(
                "course.degrees",
                value.as_f64().unwrap_or(f64::NAN).to_degrees(),
                "° true",
            )),
            "navigation.headingTrue" => samples.push(Sample::scalar(
                "heading.degrees",
                value.as_f64().unwrap_or(f64::NAN).to_degrees(),
                "° true",
            )),
            _ => return true,
        }
        if own {
            "mayara".into()
        } else {
            format!("mayara/ais/{context}")
        }
    } else {
        return true;
    };
    let mut q = s.quality.lock().unwrap();
    q.receive(&source, now());
    let raw = value.to_string();
    if update.get("timestamp").is_some_and(|v| {
        v.as_str()
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .is_none()
    }) {
        return q.reject(
            &source,
            "Integrity",
            None,
            "Invalid Signal K timestamp",
            &raw,
        );
    }
    q.check(&source, &samples, stamp, &raw)
}
fn delta(s: &Shared, id: &str, v: &Value) {
    if let Some(context) = v["self"].as_str() {
        *s.context.lock().unwrap() = context.into();
    }
    let context = v["context"].as_str().unwrap_or("vessels.self");
    let own = context == "vessels.self" || context == *s.context.lock().unwrap();
    let prefix = format!("radars.{id}.");
    if let Some(updates) = v["updates"].as_array() {
        for u in updates {
            let source = u["$source"]
                .as_str()
                .or(u["source"]["label"].as_str())
                .unwrap_or("");
            let stamp = u["timestamp"]
                .as_str()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .map(|t| t.timestamp_millis() as f64 / 1000.)
                .unwrap_or_else(now);
            if let Some(values) = u["values"].as_array() {
                for item in values {
                    let path = item["path"].as_str().unwrap_or("");
                    let value = &item["value"];
                    if !source.starts_with("DNG.bridge.")
                        && !admit_signalk(s, id, own, context, path, value, stamp, u)
                    {
                        continue;
                    }
                    if own && path.starts_with(&(prefix.clone() + "controls.")) {
                        let key = &path[prefix.len() + 9..];
                        s.state.lock().unwrap().controls[key] = if value.is_object() {
                            value.clone()
                        } else {
                            json!({"value":value})
                        };
                    } else if own && path.starts_with(&(prefix.clone() + "targets.")) {
                        let key = &path[prefix.len() + 8..];
                        let mut state = s.state.lock().unwrap();
                        if value.is_null() {
                            state.tracks.remove(key);
                        } else if state.tracks.len() < 2048 || state.tracks.contains_key(key) {
                            let mut value = value.clone();
                            value["received_time"] = json!(stamp);
                            if let Some(old) =
                                state.tracks.get(key).and_then(|v| v.get("classification"))
                            {
                                value["classification"] = old.clone();
                            }
                            state.tracks.insert(key.into(), value);
                        }
                    } else if own && !source.starts_with("DNG.bridge.") {
                        s.hub.lock().unwrap().navigation(path, value, stamp);
                    } else if !own
                        && (path.starts_with("navigation.")
                            || path == "name"
                            || path == "design.aisShipType")
                    {
                        let mut state = s.state.lock().unwrap();
                        if state.ais.len() < 4096 || state.ais.contains_key(context) {
                            let a = state.ais.entry(context.into()).or_insert(json!({}));
                            a[path] = value.clone();
                            a["received_time"] = json!(stamp);
                            if path == "navigation.position" {
                                a["position_time"] = json!(stamp);
                            }
                        }
                    }
                }
            }
        }
    }
}
async fn perform(s: &Shared, c: &Config, v: &Value) -> anyhow::Result<()> {
    anyhow::ensure!(valid(v), "Invalid command");
    if v["kind"] == "demo_position" {
        anyhow::ensure!(c.demo, "Manual position is available only in demo mode");
        s.state.lock().unwrap().demo_position = Some([
            v["latitude"].as_f64().unwrap(),
            v["longitude"].as_f64().unwrap(),
        ]);
        return Ok(());
    }
    if c.demo {
        anyhow::ensure!(v["kind"] == "control", "Demo does not provide ARPA");
        let key = v["id"].as_str().unwrap();
        s.state.lock().unwrap().controls[key] = v["value"].clone();
        return Ok(());
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()?;
    let list = fetch(&http, format!("{}{RADARS}", c.mayara_url)).await?;
    let radars = list
        .get("radars")
        .unwrap_or(&list)
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("Invalid radar list"))?;
    let id = if c.radar_id.is_empty() {
        anyhow::ensure!(radars.len() == 1, "Select Radar ID");
        radars.keys().next().unwrap().clone()
    } else {
        c.radar_id.clone()
    };
    let base = format!("{}{RADARS}/{id}", c.mayara_url.trim_end_matches('/'));
    let response = if v["kind"] == "control" {
        http.put(format!("{base}/controls/{}", v["id"].as_str().unwrap()))
            .json(&v["value"])
            .send()
            .await?
    } else {
        let own = s.nav.lock().unwrap().snapshot(now());
        anyhow::ensure!(
            own.lat.is_some() && own.orientation.is_some() && own.age < 120.,
            "Acquisition requires own position and orientation"
        );
        http.post(format!("{base}/targets"))
            .json(&json!({"latitude":v["latitude"],"longitude":v["longitude"]}))
            .send()
            .await?
    };
    let response = response.error_for_status()?;
    s.log(
        "Commands",
        format!(
            "Request accepted; awaiting reported state. {}",
            response
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect::<String>()
        ),
    );
    Ok(())
}
pub async fn master(s: Arc<Shared>, mut rx: tokio::sync::mpsc::Receiver<Value>) {
    let mut c = s.config.lock().unwrap().clone();
    let mut managed = Managed {
        child: None,
        s: s.clone(),
    };
    if let Err(e) = managed.apply(&c, false) {
        s.log("Server", e.to_string());
    }
    let mut task = tokio::spawn(source(s.clone(), c.clone()));
    while let Some(v) = rx.recv().await {
        if s.stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        if let Err(e) = check_operational_control(&s, &v) {
            *s.operator_notice.lock().unwrap() = Some(e.to_string());
            s.log("Commands", e.to_string());
            continue;
        }
        match v["kind"].as_str() {
            Some("config") => match serde_json::from_value::<Config>(v["config"].clone()) {
                Ok(next) => {
                    if let Err(e) = next.save() {
                        s.log("Server", e.to_string());
                        continue;
                    }
                    let changed = c.demo != next.demo
                        || c.mayara_url != next.mayara_url
                        || c.radar_id != next.radar_id
                        || c.interface != next.interface
                        || c.managed != next.managed;
                    if changed {
                        task.abort();
                    }
                    if let Err(e) = managed.apply(&next, changed) {
                        s.log("Server", e.to_string());
                    }
                    *s.config.lock().unwrap() = next.clone();
                    c = next;
                    if changed {
                        task = tokio::spawn(source(s.clone(), c.clone()));
                    }
                    s.log(
                        "Server",
                        "Settings saved. Listen/UDP bind changes require application restart.",
                    );
                }
                Err(e) => s.log("Server", e.to_string()),
            },
            Some("safety_arm") => {
                if valid(&v) {
                    let mut next = c.clone();
                    next.safety.enabled = v["enabled"].as_bool().unwrap();
                    match next.save() {
                        Ok(()) => {
                            *s.config.lock().unwrap() = next.clone();
                            c = next;
                        }
                        Err(e) => {
                            s.log("Commands", e.to_string());
                            s.status(format!("Grounding configuration required: {e}"));
                        }
                    }
                }
            }
            Some("mayara_restart") => {
                if let Err(e) = managed.apply(&c, true) {
                    s.log("Server", e.to_string());
                }
            }
            Some(
                "alert_ack" | "alert_ack_all" | "fusion_link" | "fusion_split" | "fusion_reset",
            ) => {
                if valid(&v) {
                    let mut q = s.system_commands.lock().unwrap();
                    if q.len() < 128 {
                        q.push_back(v);
                    }
                }
            }
            Some("marker_bind") => {
                if !valid(&v) {
                    continue;
                }
                if let Some(target) = s.target(v["antenna_id"].as_str().unwrap_or("")) {
                    let mut state = target.state.lock().unwrap();
                    let track = v["track_id"].as_str().unwrap();
                    let marker = v["marker_id"].as_str().unwrap();
                    if state
                        .tracks
                        .get(track)
                        .is_some_and(|t| now() - t["received_time"].as_f64().unwrap_or(0.) < 5.)
                    {
                        if crate::acquisition::begin(&mut state, marker, 0., 0., now()).is_ok() {
                            let a = state.acquisitions.get_mut(marker).unwrap();
                            a.track = Some(track.into());
                            a.status = "TRACKING".into();
                        }
                    } else {
                        s.log("Commands", "Selected track is unavailable or stale");
                    }
                }
            }
            Some("marker") => {
                let id = v["antenna_id"].as_str().unwrap_or("");
                let Some(target) = s.target(id) else {
                    s.log("Commands", "Radar no longer exists");
                    continue;
                };
                if valid(&v) {
                    let m: Marker = serde_json::from_value(v["marker"].clone()).unwrap();
                    let mut state = target.state.lock().unwrap();
                    if let Some(id) = &m.track
                        && let Some(t) = state.tracks.get_mut(id)
                    {
                        t["classification"] = json!(m.classification);
                    }
                    if let Some(old) = state.markers.iter_mut().find(|x| x.id == m.id) {
                        *old = m;
                    } else if state.markers.len() < 512 {
                        state.markers.push(m);
                    }
                }
            }
            _ => {
                let Some(target) = s.target(v["antenna_id"].as_str().unwrap_or("")) else {
                    s.log("Commands", "Radar no longer exists");
                    continue;
                };
                let mut cfg = c.clone();
                cfg.radar_id = target.state.lock().unwrap().radar_id.clone();
                let marker = v["marker_id"].as_str().unwrap_or("");
                if v["kind"] == "acquire" && !marker.is_empty() {
                    if let Err(e) = crate::acquisition::begin(
                        &mut target.state.lock().unwrap(),
                        marker,
                        v["latitude"].as_f64().unwrap_or(f64::NAN),
                        v["longitude"].as_f64().unwrap_or(f64::NAN),
                        now(),
                    ) {
                        s.log("Commands", e.to_string());
                        continue;
                    }
                }
                if let Err(e) = perform(&target, &cfg, &v).await {
                    *s.operator_notice.lock().unwrap() = Some(e.to_string());
                    s.log("Commands", e.to_string());
                    if let Some(a) = target.state.lock().unwrap().acquisitions.get_mut(marker) {
                        a.status = format!("FAILED · {e}");
                    }
                }
            }
        }
    }
    task.abort();
}
fn demo_range(value: &Value) -> u32 {
    value
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 1. && *v <= 1_000_000.)
        .unwrap_or(1852.)
        .round() as u32
}
fn demo_intensity(normalized_distance: f64) -> u8 {
    (64. + 191. * (1. - normalized_distance).clamp(0., 1.)).round() as u8
}
async fn demo(s: Arc<Shared>) {
    s.status("SIMULATOR — synthetic radar and navigation");
    {
        let mut state = s.state.lock().unwrap();
        state.online = true;
        state.radar_id = "demo".into();
        state.radar_epoch = rand::random::<u64>();
        state.tracks.clear();
        state.radar = "DEMO / synthetic".into();
        state.demo_position = Some([52., 4.]);
        state.controls = json!({"range":{"value":1852},"power":{"value":2},"gain":{"value":65},"sea":{"value":25},"rain":{"value":0}});
        state.caps = json!({"spokesPerRevolution":1024,"minRange":50,"maxRange":88896,"supportedRanges":[50,100,200,400,800,926,1200,1852,3704,7408,14816,29632,59264,88896]});
    }
    let mut a = 0;
    let mut timer = tokio::time::interval(Duration::from_micros(3000));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let state = s.state.lock().unwrap().clone();
        {
            let mut n = s.nav.lock().unwrap();
            let [lat, lon] = state.demo_position.unwrap_or([52., 4.]);
            n.fix(lat, lon, now());
            n.own.heading = Some(0.);
            n.own.heading_time = now();
            n.own.speed = Some(0.);
            n.own.course = Some(0.);
            n.own.motion_time = now();
        }
        if state.controls["power"]["value"] == 1 {
            continue;
        }
        let range = demo_range(&state.controls["range"]["value"]);
        let mut data = vec![0; 512];
        let t = a as f64 / 1024. * std::f64::consts::TAU;
        for (i, v) in data.iter_mut().enumerate() {
            let (x, y) = (i as f64 * t.sin(), i as f64 * t.cos());
            let distance = ((x - 150. - (now() / 12.).sin() * 35.).hypot(y - 220.) / 8.)
                .min((x + 160.).hypot(y + 90.) / 12.)
                .min(((x + 280.).abs() / 10.).max(y.abs() / 180.));
            if distance < 1. {
                *v = demo_intensity(distance);
            } else if i < 80 && (a as usize * 13 + i * 7) % 29 == 0 {
                *v = 28
            }
        }
        let _ = s.video.send(
            wire::Spoke {
                spokes: 1024,
                angle: a,
                range,
                bearing: None,
                time: now(),
                data,
            }
            .pack(),
        );
        s.state.lock().unwrap().last_video = now();
        a = (a + 1) % 1024;
    }
}
pub async fn client(s: Arc<Shared>, mut rx: tokio::sync::mpsc::Receiver<Value>) {
    let remote = s.clone();
    tokio::spawn(async move {
        loop {
            let c = remote.config.lock().unwrap().clone();
            let result = client_stream(remote.clone(), &c).await;
            {
                let mut state = remote.state.lock().unwrap();
                state.online = false;
                for r in state.radars.values_mut() {
                    r.online = false;
                    r.status = "Master connection lost".into();
                }
            }

            remote.status(format!(
                "Master disconnected: {}",
                result.err().map(|e| e.to_string()).unwrap_or_default()
            ));
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(7))
        .build()
        .unwrap();
    while let Some(mut v) = rx.recv().await {
        let c = s.config.lock().unwrap().clone();
        let setup = v["kind"] == "config";
        let endpoint = if setup { "config" } else { "command" };
        let mut request = http
            .post(format!(
                "{}/api/{endpoint}",
                c.server_url.trim_end_matches('/')
            ))
            .bearer_auth(&c.key);
        if let Some(password) = v["maintenance_password"].as_str() {
            request = request.header("x-dng-password", password);
        }
        if let Some(obj) = v.as_object_mut() {
            obj.remove("maintenance_password");
        }
        let body = if setup { &v["config"] } else { &v };
        match request.json(body).send().await {
            Ok(r) if r.status().is_success() => {
                s.log("Commands", "Master accepted request");
                if setup && let Some(key) = v["config"]["key"].as_str() {
                    let mut local = s.config.lock().unwrap();
                    if local.key != key {
                        local.key = key.into();
                        if let Err(e) = local.save() {
                            s.log("Network", e.to_string());
                        }
                    }
                }
            }
            Ok(r) => {
                let status = r.status();
                let body = r.text().await.unwrap_or_default();
                let msg = format!(
                    "Server declined request ({status}) · {}",
                    body.chars().take(180).collect::<String>()
                );
                s.log("Commands", &msg);
                *s.operator_notice.lock().unwrap() = Some(msg);
            }
            Err(e) => {
                s.log("Network", e.to_string());
                *s.operator_notice.lock().unwrap() =
                    Some("Could not send the request to the server".into());
            }
        }
    }
}
async fn client_stream(s: Arc<Shared>, c: &Config) -> anyhow::Result<()> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut request = wsurl(&c.server_url, "/api/stream")?.into_client_request()?;
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {}", c.key).parse()?);
    request
        .headers_mut()
        .insert("x-dng-protocol", "DNG-RUST/3".parse()?);
    let (ws, _) = tokio_tungstenite::connect_async(request).await?;
    s.log("Network", "Connected to master");
    let (_, mut input) = ws.split();
    loop {
        let current = s.config.lock().unwrap().clone();
        anyhow::ensure!(
            current.server_url == c.server_url && current.key == c.key,
            "Connection settings changed; reconnecting"
        );
        let msg = match tokio::time::timeout(Duration::from_secs(1), input.next()).await {
            Ok(Some(msg)) => msg,
            Ok(None) => break,
            Err(_) => continue,
        };
        match msg? {
            tokio_tungstenite::tungstenite::Message::Binary(b) => {
                if wire::untag(&b).is_ok() {
                    let _ = s.video.send(b.to_vec());
                }
            }
            tokio_tungstenite::tungstenite::Message::Text(t) => {
                let v: Value = serde_json::from_str(&t)?;
                if v["type"] == "state" {
                    anyhow::ensure!(
                        v["state"]["protocol"] == "DNG-RUST/3",
                        "Incompatible Master: install Rust 0.3 on all computers"
                    );
                    *s.state.lock().unwrap() = serde_json::from_value::<State>(v["state"].clone())?;
                }
            }
            _ => {}
        }
    }
    anyhow::bail!("Stream ended")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_upstream_track_cannot_replace_accepted_track() {
        let (s, _) = Shared::new(Config::default());
        delta(
            &s,
            "A",
            &json!({"updates":[{"values":[{"path":"radars.A.targets.r1","value":{"position":{"latitude":52.,"longitude":4.},"motion":{"speed":3.,"course":0.}}}]}]}),
        );
        let old = s.state.lock().unwrap().tracks["r1"].clone();
        delta(
            &s,
            "A",
            &json!({"updates":[{"values":[{"path":"radars.A.targets.r1","value":{"position":{"latitude":52.,"longitude":4.},"motion":{"speed":3000.,"course":0.}}}]}]}),
        );
        assert_eq!(s.state.lock().unwrap().tracks["r1"], old);
        assert!(s.quality.lock().unwrap().snapshot(now()).rejected_total > 0);
    }
    #[test]
    fn auth_and_power() {
        let (s, _) = Shared::new(Config::default());
        let mut h = HeaderMap::new();
        assert!(!auth(&s, &h));
        h.insert(
            "authorization",
            format!("Bearer {}", s.config.lock().unwrap().key)
                .parse()
                .unwrap(),
        );
        assert!(auth(&s, &h));
        for p in [0, 3, 4] {
            assert!(!valid(
                &json!({"kind":"control","id":"power","value":{"value":p}})
            ));
        }
        assert!(valid(
            &json!({"kind":"control","id":"power","value":{"value":2}})
        ));
    }
    #[test]
    fn reflection_does_not_refresh() {
        let (s, _) = Shared::new(Config::default());
        delta(
            &s,
            "x",
            &json!({"updates":[{"$source":"DNG.bridge.dr_position","values":[{"path":"navigation.position","value":{"latitude":52.,"longitude":4.}}]}]}),
        );
        s.hub
            .lock()
            .unwrap()
            .compose(&mut s.nav.lock().unwrap(), now());
        assert!(s.nav.lock().unwrap().own.lat.is_none());
        delta(
            &s,
            "x",
            &json!({"updates":[{"$source":"real.gps","values":[{"path":"navigation.position","value":{"latitude":52.,"longitude":4.}}]}]}),
        );
        s.hub
            .lock()
            .unwrap()
            .compose(&mut s.nav.lock().unwrap(), now());
        assert_eq!(s.nav.lock().unwrap().own.lat, Some(52.));
    }
}

#[cfg(test)]
mod demo_tests {
    use super::*;
    #[tokio::test]
    async fn manual_position_is_validated_and_demo_only() {
        let (s, _) = Shared::new(Config::default());
        let mut c = Config::default();
        let cmd = json!({"kind":"demo_position","latitude":-33.9,"longitude":151.2});
        assert!(perform(&s, &c, &cmd).await.is_err());
        assert!(s.state.lock().unwrap().demo_position.is_none());
        c.demo = true;
        perform(&s, &c, &cmd).await.unwrap();
        assert_eq!(s.state.lock().unwrap().demo_position, Some([-33.9, 151.2]));
        for (lat, lon) in [(91., 0.), (0., 181.)] {
            assert!(
                perform(
                    &s,
                    &c,
                    &json!({"kind":"demo_position","latitude":lat,"longitude":lon})
                )
                .await
                .is_err()
            );
        }
        assert_eq!(demo_range(&json!(7408.0)), 7408);
        assert_eq!(demo_range(&json!(926)), 926);
        assert_eq!(demo_range(&json!(-10)), 1852);
        assert!(demo_intensity(0.) > demo_intensity(0.5));
        assert!(demo_intensity(0.5) > demo_intensity(0.99));
    }
}
