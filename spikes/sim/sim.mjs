// Defib simulation on real pump.fun trades (data/*.json from collect.mjs).
//  Part 1 — charge threshold: each coin's real trade flow is treated as a possible $DEFIB
//           volume profile; creator fees feed the charge vault; we replay the threshold rule.
//  Part 2 — heart: replay real trades on a constant-product curve with heart trades interleaved.
import fs from "node:fs";

const LAMPORTS = 1e9;
const coins = fs.readdirSync("data").map((f) => JSON.parse(fs.readFileSync("data/" + f))).filter((c) => !c.skipped)
  .filter((c) => c.trades.length >= 5).map((c) => ({ ...c, step: c.step ?? 1, trades: c.trades.filter((t) => t.t > 0).sort((a, b) => a.t - b.t) }))
  .filter((c) => c.trades.every((t) => t.vsol >= 25e9 && t.vsol <= 600e9)); // SOL-quoted curves only
const sol = (l) => l / LAMPORTS;
const pct = (a, p) => { if (!a.length) return NaN; const s = [...a].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const fmt = (x, d = 2) => (Number.isFinite(x) ? x.toFixed(d) : "—");
const DEFIB_CREATOR_BPS = 30; // SOL-quoted coin: standard schedule 0.30% (pump 6091)

function classify(c) {
  const vol = c.trades.reduce((s, t) => s + sol(t.sol), 0) * c.step;
  return c.meta.complete ? "graduated" : vol > 30 ? "mid" : "weak";
}

// ---------------- Part 1: charge threshold ----------------
function simThreshold(c, P) {
  const tr = c.trades; if (!tr.length) return null;
  const t0 = tr[0].t;
  let ema = 0, lastT = t0, accrued = 0, vault = 0, T = P.T0, n = 0, lastDis = t0;
  const out = [];
  const half = P.halfLifeMin * 60;
  for (const t of tr) {
    const fee = sol(t.sol) * c.step * DEFIB_CREATOR_BPS / 1e4;
    const dt = Math.max(1, t.t - lastT);
    const a = Math.pow(0.5, dt / half);
    ema = ema * a + (fee / (dt / 60)) * (1 - a); // SOL/min
    lastT = t.t; accrued += fee;
    if (accrued >= P.claimMin || accrued + vault >= T) { vault += accrued; accrued = 0; }
    if (vault >= T) {
      out.push({ at: t.t - t0, size: vault, interval: t.t - lastDis });
      lastDis = t.t; n++; vault = 0;
      const target = ema * P.W;
      T = Math.min(P.Tmax, Math.max(P.Tmin, Math.min(T * P.g, Math.max(T * 0.8, target))));
    }
    // quiet decay: if no discharge for 3·W, threshold eases ×0.8 (not below Tmin)
    if (t.t - lastDis > 3 * P.W * 60 && T > P.Tmin) { T = Math.max(P.Tmin, T * 0.8); lastDis = t.t - 2 * P.W * 60; }
  }
  const totalFee = tr.reduce((s, t) => s + sol(t.sol) * c.step * DEFIB_CREATOR_BPS / 1e4, 0);
  return { n, first: out[0]?.at, intervals: out.slice(1).map((o) => o.interval), sizes: out.map((o) => o.size), totalFee, span: tr.at(-1).t - t0 };
}

// ---------------- Part 2: heart ----------------
const FEE = 0.0125; // protocol+creator+lp approximations on the curve
function buyOnCurve(s, solIn) { const net = solIn * (1 - FEE); const k = s.vs * s.vt; const vs = s.vs + net; const out = s.vt - k / vs; s.vs = vs; s.vt -= out; return out; }
function sellOnCurve(s, tokIn) { const k = s.vs * s.vt; const vt = s.vt + tokIn; const out = s.vs - k / vt; s.vt = vt; s.vs -= out; return out * (1 - FEE); }
const price = (s) => s.vs / s.vt;

function simHeart(c, H, { heart = true } = {}) {
  const tr = c.trades; if (tr.length < 5) return null;
  const s = { vs: 30, vt: 1.073e9 }; // pump initial virtual reserves (SOL, whole tokens)
  let vault = H.capital, tok = 0, burned = 0, heartVol = 0, traderVol = 0, ref = null, lastHeartT = -1e9, lastMoveT = tr[0].t;
  let quietFills = 0, trades = { DIP_BUY: 0, STRENGTH_SELL: 0, QUIET: 0 }, peak = 0, maxDD = 0, minVault = vault, spentOnFees = 0;
  const DEC = 1e6;
  for (let i = 0; i < tr.length; i++) {
    const t = tr[i];
    // heart acts before each trader trade, based on the state since the last one
    if (heart) {
      const p = price(s); if (ref == null) ref = p;
      const canTrade = t.t - lastHeartT >= H.cooldownS;
      if (canTrade) {
        let act = null;
        if (p < ref * (1 - H.d) && vault > 0.002) {
          const needed = Math.max(0, s.vs * (Math.sqrt(ref / p) - 1)); // SOL to push back to ref
          const amt = Math.min(vault * H.buyFrac, needed / (1 - FEE));
          if (amt > 0.001) { const got = buyOnCurve(s, amt); vault -= amt; heartVol += amt; const b = got * H.burn; burned += b; tok += got - b; act = "DIP_BUY"; }
        } else if (p > ref * (1 + H.u) && tok > 0) {
          const q = tok * H.sellFrac; const got = sellOnCurve(s, q); tok -= q; vault += got; heartVol += got; act = "STRENGTH_SELL";
        } else if (t.t - lastMoveT > H.quietS && vault > 0.002) {
          // quiet: small trade toward target 50/50 value balance
          const tokVal = tok * p; const amt = vault * H.quietFrac;
          if (tokVal < vault) { const got = buyOnCurve(s, amt); vault -= amt; tok += got; heartVol += amt; }
          else { const q = Math.min(tok, amt / p); const got = sellOnCurve(s, q); tok -= q; vault += got; heartVol += got; }
          act = "QUIET"; quietFills++;
        }
        if (act) { trades[act]++; lastHeartT = t.t; vault -= H.crankLamports / LAMPORTS; spentOnFees += H.crankLamports / LAMPORTS; }
      }
      ref = ref + (price(s) - ref) * H.refAlpha;
    }
    // trader trade (exact SOL in for buys, exact tokens in for sells)
    const before = price(s);
    // net trader flow since previous event = change of the real curve's virtual SOL reserves
    const prevVs = i === 0 ? 30 : sol(tr[i - 1].vsol), prevVt = i === 0 ? 1.073e9 : tr[i - 1].vtok / DEC;
    const dVs = sol(t.vsol) - prevVs, dVt = t.vtok / DEC - prevVt;
    if (dVs > 0) buyOnCurve(s, dVs / (1 - FEE)); else if (dVt > 0) sellOnCurve(s, dVt);
    traderVol += sol(t.sol) * c.step;
    if (Math.abs(price(s) / before - 1) > 0.001) lastMoveT = t.t;
    // creator fee 80% → heart vault (Reborn on SOL: standard schedule)
    if (heart) vault += sol(t.sol) * c.step * H.creatorBps / 1e4 * 0.8;
    const p = price(s); peak = Math.max(peak, p); maxDD = Math.max(maxDD, 1 - p / peak);
    minVault = Math.min(minVault, vault);
  }
  return { heartVol, traderVol, share: heartVol / (heartVol + traderVol), burned, vault, minVault, maxDD, trades, quietFills, finalPrice: price(s), spentOnFees };
}

// ---------------- run ----------------
const groups = {};
for (const c of coins) (groups[classify(c)] ??= []).push(c);
console.log("coins:", coins.length, Object.fromEntries(Object.entries(groups).map(([k, v]) => [k, v.length])),
  "trades:", coins.reduce((s, c) => s + c.trades.length, 0));

console.log("\n=== Part 1: charge threshold (fee 0.30% of volume, T0 = 0.1 + 0.02 overhead) ===");
for (const W of [5, 10, 20]) {
  const P = { T0: 0.12, Tmin: 0.12, Tmax: 50, W, g: 1.5, halfLifeMin: 20, claimMin: 0.05 };
  for (const [g, cs] of Object.entries(groups)) {
    const r = cs.map((c) => simThreshold(c, P)).filter(Boolean);
    const firsts = r.map((x) => x.first).filter((x) => x != null);
    const ints = r.flatMap((x) => x.intervals);
    console.log(`W=${W}m ${g.padEnd(9)} coins ${r.length} | reached 1st discharge: ${firsts.length}/${r.length}, median t1 ${fmt(pct(firsts, 0.5) / 60, 1)}m | discharges/coin median ${pct(r.map((x) => x.n), 0.5)} max ${Math.max(...r.map((x) => x.n))} | interval median ${fmt(pct(ints, 0.5) / 60, 1)}m p90 ${fmt(pct(ints, 0.9) / 60, 1)}m | size median ${fmt(pct(r.flatMap((x) => x.sizes), 0.5), 3)} SOL`);
  }
}

console.log("\n=== Part 2: heart grid (Reborn coin on SOL, creator fee 0.30% → 80% heart) ===");
const base = { capital: 0.05, d: 0.03, u: 0.08, buyFrac: 0.15, sellFrac: 0.10, burn: 0.20, quietS: 75, quietFrac: 0.015, cooldownS: 1, refAlpha: 0.05, creatorBps: 30, crankLamports: 10000 };
const results = [];
for (const d of [0.02, 0.03, 0.05, 0.08]) for (const u of [0.05, 0.08, 0.12]) for (const buyFrac of [0.10, 0.15, 0.25]) for (const refAlpha of [0.02, 0.05, 0.15]) {
  const H = { ...base, d, u, buyFrac, refAlpha };
  const rs = coins.map((c) => { const h = simHeart(c, H), n = simHeart(c, H, { heart: false }); return h && n ? { h, n } : null; }).filter(Boolean);
  const ddGain = pct(rs.map((x) => x.n.maxDD - x.h.maxDD), 0.5);
  const share = pct(rs.map((x) => x.h.share), 0.5);
  const survive = rs.filter((x) => x.h.minVault > 0.2 * base.capital).length / rs.length;
  const vaultEnd = pct(rs.map((x) => x.h.vault / base.capital), 0.5);
  results.push({ d, u, buyFrac, refAlpha, ddGain, share, survive, vaultEnd, score: ddGain * survive - Math.max(0, share - 0.3) });
}
results.sort((a, b) => b.score - a.score);
console.log("top 8 by score (median drawdown reduction × vault survival, penalty if heart share > 30%):");
for (const r of results.slice(0, 8)) console.log(`d=${r.d} u=${r.u} buy=${r.buyFrac} refα=${r.refAlpha} | ΔmaxDD median ${fmt(r.ddGain * 100, 1)}pp | heart share ${fmt(r.share * 100, 1)}% | vault>20% kept ${fmt(r.survive * 100, 0)}% | vault end ×${fmt(r.vaultEnd, 2)}`);
const b = results.find((r) => r.d === base.d && r.u === base.u && r.buyFrac === base.buyFrac && r.refAlpha === base.refAlpha);
console.log(`baseline (Heartbeat d=3% u=8% buy=15% refα=0.05): ΔmaxDD ${fmt(b.ddGain * 100, 1)}pp | share ${fmt(b.share * 100, 1)}% | survive ${fmt(b.survive * 100, 0)}% | vault end ×${fmt(b.vaultEnd, 2)}`);

const best = { ...base, ...results[0] };
console.log("\nper-group with best params:");
for (const [g, cs] of Object.entries(groups)) {
  const rs = cs.map((c) => ({ h: simHeart(c, best), n: simHeart(c, best, { heart: false }) })).filter((x) => x.h);
  const sum = (f) => rs.reduce((s, x) => s + f(x), 0);
  console.log(`${g.padEnd(9)} n=${rs.length} | heart vol ${fmt(sum((x) => x.h.heartVol), 2)} SOL vs trader ${fmt(sum((x) => x.h.traderVol), 1)} SOL | burned ${fmt(sum((x) => x.h.burned) / 1e6, 2)}M tok | trades dip/sell/quiet ${sum((x) => x.h.trades.DIP_BUY)}/${sum((x) => x.h.trades.STRENGTH_SELL)}/${sum((x) => x.h.trades.QUIET)} | maxDD med ${fmt(pct(rs.map((x) => x.n.maxDD), 0.5) * 100, 0)}% → ${fmt(pct(rs.map((x) => x.h.maxDD), 0.5) * 100, 0)}% | crank comp ${fmt(sum((x) => x.h.spentOnFees), 4)} SOL`);
}
fs.writeFileSync("results.json", JSON.stringify({ at: new Date().toISOString(), coins: coins.length, grid: results }, null, 1));

console.log("\n=== chosen vs Heartbeat base ===");
for (const [label, over] of [["Heartbeat base d3 u8 buy15 α5", {}], ["chosen d5 u8 buy20 α10", { d: 0.05, u: 0.08, buyFrac: 0.20, refAlpha: 0.10 }]]) {
  const H = { ...base, ...over };
  for (const [g, cs] of Object.entries(groups)) {
    const rs = cs.map((c) => ({ h: simHeart(c, H), n: simHeart(c, H, { heart: false }) })).filter((x) => x.h);
    const surv = rs.filter((x) => x.h.minVault > 0.2 * base.capital).length / rs.length;
    console.log(`${label.padEnd(30)} ${g.padEnd(9)} survive ${fmt(surv * 100, 0)}% | vault end med ×${fmt(pct(rs.map((x) => x.h.vault / base.capital), 0.5), 2)} | share ${fmt(pct(rs.map((x) => x.h.share), 0.5) * 100, 2)}% | trades dip/sell/quiet ${rs.reduce((s, x) => s + x.h.trades.DIP_BUY, 0)}/${rs.reduce((s, x) => s + x.h.trades.STRENGTH_SELL, 0)}/${rs.reduce((s, x) => s + x.h.trades.QUIET, 0)} | burned ${fmt(rs.reduce((s, x) => s + x.h.burned, 0) / 1e6, 2)}M`);
  }
}
