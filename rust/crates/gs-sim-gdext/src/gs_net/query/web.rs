//! WebSocket queries share DQP's requested sections and admission rules. Their connections
//! carry an idle deadline and are capped in total and per remote address.
use super::*;
use godot::classes::{Json, StreamPeerTcp, TcpServer, WebSocketPeer};
use godot::global::Error;

const MAX_CLIENTS: usize = 32;
const MAX_REQUEST: usize = 4096;
const IDLE: i64 = 30000;
fn socket(client: &VarDictionary) -> Option<Gd<WebSocketPeer>> {
    client.get("ws")?.try_to().ok()
}
fn tcp(client: &VarDictionary) -> Option<Gd<StreamPeerTcp>> {
    client.get("tcp")?.try_to().ok()
}
pub(super) fn close(client: &VarDictionary) {
    if let Some(mut ws) = socket(client) {
        ws.close();
    }
    if let Some(mut peer) = tcp(client) {
        peer.disconnect_from_host();
    }
}
pub(super) fn send(client: &VarDictionary, body: VarDictionary) {
    if let Some(mut ws) = socket(client)
        && ws.get_ready_state().ord() == 1
    {
        ws.send_text(&Json::stringify(&body.to_variant()));
    }
}
pub(super) fn answer(host: &mut Obj, client: &VarDictionary, text: GString) {
    if !dqp::enabled(host) {
        send(
            client,
            vdict! {"code"=>"state","error"=>"Queries are disabled."},
        );
        return;
    }
    let address = client.at("address").to::<GString>();
    if !credits(host, &address) {
        send(
            client,
            vdict! {"code"=>"rate_limited","error"=>"Slow down."},
        );
        return;
    }
    let request = if text.to_string().trim().is_empty() {
        VarDictionary::new()
    } else if let Ok(body) = dqp::json(&text).try_to::<VarDictionary>() {
        body
    } else {
        send(
            client,
            vdict! {"code"=>"parse","error"=>"Send a JSON object."},
        );
        return;
    };
    let sections = source::sections(&request);
    bump(host, "_answered");
    source::note(host);
    host.emit_signal("query_answered", vslice![address, sections]);
    send(client, dqp::body(host, &request, sections));
}
pub(super) fn step(host: &mut Obj, mut client: VarDictionary) -> bool {
    if millis() - client.at("last_seen").to::<i64>() > IDLE {
        return false;
    }
    if let Some(mut ws) = socket(&client) {
        ws.poll();
        match ws.get_ready_state().ord() {
            3 => return false,
            1 => {}
            _ => return true,
        }
        while ws.get_available_packet_count() > 0 {
            client.set("last_seen", millis());
            let frame = ws.get_packet();
            if frame.len() > MAX_REQUEST {
                return false;
            }
            answer(host, &client, frame.get_string_from_utf8());
        }
        return true;
    }
    false
}
pub(super) fn poll(host: &mut Obj) {
    let Some(mut listener) = obj(host, "_tcp").and_then(|node| node.try_cast::<TcpServer>().ok())
    else {
        return;
    };
    let mut clients = host.get("_ws_clients").to::<Array<VarDictionary>>();
    while listener.is_connection_available() {
        let Some(mut peer) = listener.take_connection() else {
            break;
        };
        if clients.len() >= MAX_CLIENTS {
            peer.disconnect_from_host();
            continue;
        }
        let address = peer.get_connected_host();
        let held = clients
            .iter_shared()
            .map(|client| client.at("address").to::<GString>().to_string());
        let limit = number(host, "websocket_per_address");
        if admission::crowded(held, &address.to_string(), limit) {
            peer.disconnect_from_host();
            continue;
        }
        // The upgrade request is the WebSocket peer's to read, so nothing reads it first.
        let mut ws = WebSocketPeer::new_gd();
        if ws.accept_stream(&peer) != Error::OK {
            peer.disconnect_from_host();
            continue;
        }
        clients.push(&vdict! {"tcp"=>&peer,"ws"=>&ws,"address"=>&address,"last_seen"=>millis()});
    }
    let mut active = Array::<VarDictionary>::new();
    for client in clients.iter_shared() {
        if step(host, client.clone()) {
            active.push(&client);
        } else {
            close(&client);
        }
    }
    host.set("_ws_clients", &active.to_variant());
}
