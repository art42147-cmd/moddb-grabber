// Cloudflare Worker: counts anonymous installs seen recently. Stores only a random id and a timestamp.
const WEEK = 7 * 24 * 3600 * 1000;
const cors = { "Access-Control-Allow-Origin": "*", "Access-Control-Allow-Headers": "content-type" };
const json = (data, status = 200) =>
  new Response(JSON.stringify(data), { status, headers: { ...cors, "content-type": "application/json" } });

export default {
  async fetch(req, env) {
    const { pathname } = new URL(req.url);
    if (req.method === "OPTIONS") return new Response(null, { headers: cors });

    if (req.method === "POST" && pathname === "/ping") {
      let body;
      try { body = await req.json(); } catch { return json({ error: "bad json" }, 400); }
      if (typeof body.id !== "string" || !/^[0-9a-f]{32}$/.test(body.id)) return json({ error: "bad id" }, 400);
      await env.DB.prepare("INSERT INTO pings (id, seen) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET seen = ?2")
        .bind(body.id, Date.now()).run();
      return json({ ok: true });
    }

    if (req.method === "GET" && pathname === "/stats") {
      const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM pings WHERE seen > ?1").bind(Date.now() - WEEK).first();
      return json({ active: row.n });
    }
    return json({ error: "not found" }, 404);
  },
};
