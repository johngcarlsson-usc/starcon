// starcon signaling server: a Cloudflare Worker + Durable Object that
// speaks the matchbox_server wire protocol (matchbox_protocol 0.14, JSON),
// so the unmodified matchbox_socket client in the game can use it.
//
// Protocol (server -> client):  {"IdAssigned":"<uuid>"}  {"NewPeer":"<uuid>"}
//                               {"PeerLeft":"<uuid>"}
//                               {"Signal":{"sender":"<uuid>","data":<any>}}
// Protocol (client -> server):  "KeepAlive"
//                               {"Signal":{"receiver":"<uuid>","data":<any>}}
//
// Rooms: ws(s)://host/<room>?next=N. Same semantics as matchbox_server's
// matchmaking topology: everyone who joins the same <room> with the same N
// is put in the current group; each newcomer is announced (NewPeer) to the
// peers already in that group; once a group holds N peers it is sealed and
// the next arrival starts a fresh group. Without ?next the room is one
// open-ended group. PeerLeft goes to the rest of the leaver's group.
//
// Also: GET /turn mints short-lived Cloudflare TURN credentials (when the
// TURN_KEY_ID / TURN_KEY_API_TOKEN secrets are set), so no relay password
// ships in the game client. GET / is a health check.

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, OPTIONS",
  "Cache-Control": "no-store",
};

export default {
  async fetch(request, env) {
    const url = new URL(request.url);

    if (request.method === "OPTIONS") {
      return new Response(null, { headers: CORS });
    }

    if (request.headers.get("Upgrade") === "websocket") {
      const room = decodeURIComponent(url.pathname.replace(/^\/+/, ""));
      if (!room || room.length > 200) {
        return new Response("bad room", { status: 400 });
      }
      const nextRaw = url.searchParams.get("next");
      const next = nextRaw && /^\d+$/.test(nextRaw) ? parseInt(nextRaw, 10) : 0;
      if (next > 16) return new Response("next too large", { status: 400 });
      // One Durable Object per (room, next) — exactly matchbox's room key.
      const id = env.ROOMS.idFromName(`${room}|${next}`);
      return env.ROOMS.get(id).fetch(request);
    }

    if (url.pathname === "/turn") {
      return turnCredentials(env);
    }

    if (url.pathname === "/" || url.pathname === "/health") {
      return new Response("starcon signaling: ok\n", { headers: CORS });
    }
    return new Response("not found", { status: 404, headers: CORS });
  },
};

// Mint a TURN credential via Cloudflare Realtime and reduce it to the one
// shape the game uses: a single {urls, username, credential}, TCP/TLS only.
// (matchbox gathers ICE non-trickle, so any unreachable UDP relay stalls
// the connect; TCP relays proved fast and reliable for our players.)
async function turnCredentials(env) {
  const json = (obj, status = 200) =>
    new Response(JSON.stringify(obj), {
      status,
      headers: { ...CORS, "Content-Type": "application/json" },
    });
  if (!env.TURN_KEY_ID || !env.TURN_KEY_API_TOKEN) {
    return json({ error: "turn not configured" }, 503);
  }
  const res = await fetch(
    `https://rtc.live.cloudflare.com/v1/turn/keys/${env.TURN_KEY_ID}/credentials/generate-ice-servers`,
    {
      method: "POST",
      headers: {
        Authorization: `Bearer ${env.TURN_KEY_API_TOKEN}`,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ ttl: 6 * 3600 }),
    },
  );
  if (!res.ok) {
    return json({ error: `turn upstream ${res.status}` }, 502);
  }
  const body = await res.json();
  // generate-ice-servers → {iceServers:[{urls:[..]},{urls:[..],username,credential}]}
  // older generate      → {iceServers:{urls:[..],username,credential}}
  const list = Array.isArray(body.iceServers) ? body.iceServers : [body.iceServers];
  const turn = list.find((s) => s && s.username && s.credential);
  if (!turn) return json({ error: "no turn server in response" }, 502);
  const all = Array.isArray(turn.urls) ? turn.urls : [turn.urls];
  const tcp = all.filter((u) => /transport=tcp/.test(u));
  return json({
    urls: tcp.length ? tcp : all,
    username: turn.username,
    credential: turn.credential,
  });
}

export class Room {
  constructor(ctx, env) {
    this.ctx = ctx;
    // Current open group number. Persisted because the object can be
    // evicted from memory between messages (WebSocket hibernation).
    this.group = 0;
    ctx.blockConcurrencyWhile(async () => {
      this.group = (await ctx.storage.get("group")) ?? 0;
    });
    // matchbox clients send "KeepAlive" periodically; it is ignored in
    // webSocketMessage. (No auto-response: the client would try to parse
    // any reply as a PeerEvent.)
  }

  async fetch(request) {
    const url = new URL(request.url);
    const nextRaw = url.searchParams.get("next");
    const next = nextRaw && /^\d+$/.test(nextRaw) ? parseInt(nextRaw, 10) : 0;

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);
    const id = crypto.randomUUID();
    const groupTag = `g${this.group}`;

    const peers = this.ctx.getWebSockets(groupTag);
    this.ctx.acceptWebSocket(server, [id, groupTag]);
    server.serializeAttachment({ id, groupTag });

    server.send(JSON.stringify({ IdAssigned: id }));
    const announce = JSON.stringify({ NewPeer: id });
    for (const ws of peers) safeSend(ws, announce);

    // Seal the group once it reaches N peers.
    if (next > 0 && peers.length + 1 >= next) {
      this.group += 1;
      await this.ctx.storage.put("group", this.group);
    }

    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws, message) {
    if (typeof message !== "string") return;
    let req;
    try {
      req = JSON.parse(message);
    } catch {
      return;
    }
    if (req === "KeepAlive" || !req || !req.Signal) return;
    const { receiver, data } = req.Signal;
    if (typeof receiver !== "string") return;
    const me = ws.deserializeAttachment();
    const [target] = this.ctx.getWebSockets(receiver);
    if (target) {
      safeSend(target, JSON.stringify({ Signal: { sender: me.id, data } }));
    }
  }

  async webSocketClose(ws, code) {
    this.leave(ws);
    try {
      ws.close(code === 1005 ? 1000 : code, "bye");
    } catch {}
  }

  async webSocketError(ws) {
    this.leave(ws);
  }

  leave(ws) {
    const me = ws.deserializeAttachment();
    if (!me || me.left) return;
    ws.serializeAttachment({ ...me, left: true });
    const msg = JSON.stringify({ PeerLeft: me.id });
    for (const other of this.ctx.getWebSockets(me.groupTag)) {
      if (other !== ws) safeSend(other, msg);
    }
  }
}

function safeSend(ws, text) {
  try {
    ws.send(text);
  } catch {}
}
