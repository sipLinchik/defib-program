# defib-program

On-chain program of **Defib** (https://usedefib.com): fees of $DEFIB fill a charge; when the charge reaches its
threshold, a dead pump.fun coin is reborn as `<Name> Reborn` with its own **heart** (an on-chain market maker),
the tokens bought at launch are airdropped to the top holders of the original and of $DEFIB, and 20% of every Reborn's creator fees
buy back and burn $DEFIB.

- Program id: `H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP` (mainnet & devnet)
- Framework: [Pinocchio](https://github.com/anza-xyz/pinocchio) 0.12, SBPF v3 (SIMD-0500), no Anchor
- Upgrade authority (mainnet): Squads v4 multisig **2-of-2** (project owner + team key), see below

## Guarantees (what the code enforces)
- **There is no withdraw instruction.** SOL and tokens held by program PDAs can only go: into pump.fun / PumpSwap
  buys, into a heart vault, to airdrop recipients committed by hash, and to burns.
- `operator` (server key) can only change parameters **inside bounds compiled into the program**
  (`Params::validate`), pause/unpause, and set the $DEFIB mint **exactly once**.
- `selector` (server key) can only name the winner coin and the airdrop list of a discharge. The airdrop list is
  committed as `sha256(count || (owner || bps)*)` at `discharge_begin`; `airdrop` only follows that list, and every
  recipient must hold the original coin or $DEFIB (once its mint is set) at airdrop time. Up to 20 recipients
  (top holders of the original + top $DEFIB holders), paid in batches of ≤ 10 with progress stored on-chain.
- Reborn coins are created by CPI with a program PDA as creator; their creator-fee sharing is set **once** to
  [heart vault 80% / burn vault 20%] inside the same instruction and verified afterwards (pump_fees allows a single
  update, then `admin_revoked = true`).
- Heart trades are decided **on-chain** from curve/pool reserves (crank only supplies accounts), with cooldown,
  2% slippage guard, and the canonical PumpSwap pool PDA enforced after migration.

## Instructions
| # | Instruction | Signer(s) | Purpose |
|---|---|---|---|
| 0 | `initialize` | upgrade authority | config, charge & burn vaults, operator, selector, params |
| 1 | `set_params` | operator | tune within compiled bounds |
| 2 | `set_defib_mint` | operator | once; buyback target becomes immutable |
| 3 | `set_pause` | operator | stops discharges and heart trades (never moves funds) |
| 4 | `sync_charge` | anyone | account charge inflow, EMA of fee flow, quiet easing of threshold |
| 5 | `discharge_begin` | selector | charge ≥ threshold → whole charge into escrow `Rebirth(n)`, commit result & airdrop hashes |
| 6 | `discharge_launch` | anyone (+ new mint keypair) | atomic: pump `create_v2` → fee sharing → lock 80/20 → first buy → heart capital |
| 7 | `airdrop` | anyone | distribute the bought tokens by the committed list (in batches; nobody is paid twice) |
| 8 | `heart_tick` | anyone | DIP_BUY (+burn) / STRENGTH_SELL / QUIET on the curve (modes 1/2) or PumpSwap (3/4) |
| 9 | `burn_defib` | anyone | burn vault buys $DEFIB (curve or PumpSwap) and burns it |
| 10 | `init_heart` | anyone | heart for any coin whose fee sharing is locked to [heart 80 / burn 20] |

Charge threshold: `T_n = clamp(R·W, T·0.8, T·1.5)` within `[t_min, t_max]`, `R` = EMA of fee inflow (half-life 20 min),
`W` = target interval (10 min); quiet easing ×0.8 per window. Parameters were chosen by simulation on real pump.fun
trades (`spikes/sim/`).

## Build & test
```bash
cd programs/defib && cargo-build-sbf            # → target/deploy/defib.so (SBPF v3)
cargo test -p defib                             # unit + LiteSVM tests
```
LiteSVM tests run against the **real mainnet `.so`** of pump, pump_fees, pump_amm, Token-2022, ATA and mayhem
(dumped with `solana program dump`, kept outside the repo) and live accounts cloned into `tests/fixtures/`
(regenerate with `spikes/cpi-test/gen-fixtures.mjs` / `gen-amm-fixtures.mjs`). They include attacks with foreign
keys, forged PDAs/pools/programs, replays and pause.

## Verify the deployed program
```bash
solana-verify verify-from-repo -u https://api.mainnet-beta.solana.com \
  --program-id H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP \
  https://github.com/sipLinchik/defib-program --library-name defib \
  --base-image solanafoundation/solana-verifiable-build:4.4.2
```
Status (OtterSec): https://verify.osec.io/status/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP —
on-chain executable hash `4ceb85b7d8ef48013fb078799dce23974e55362cf836929946e76680ed6f1e7d`.

## Upgrades
pump.fun changes the account lists of its instructions from time to time, so the program is not frozen. Upgrades
require **both** signatures of the Squads 2-of-2 multisig (owner + team). The deployed hash can always be checked
against this repository with the command above.
