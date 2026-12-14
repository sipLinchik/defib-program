<p align="center">
  <a href="https://usedefib.com">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset=".github/assets/defib-banner-dark-v2.png">
      <source media="(prefers-color-scheme: light)" srcset=".github/assets/defib-banner-light-v2.png">
      <img alt="Defib — dead coins get a second life" src=".github/assets/defib-banner-light-v2.png" width="100%">
    </picture>
  </a>
</p>

<p align="center">
  <a href="https://verify.osec.io/status/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP"><img alt="Verified build" src="https://img.shields.io/badge/verified_build-OtterSec-12B76A?style=flat-square&logo=checkmarx&logoColor=white"></a>
  <a href="https://solscan.io/account/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP"><img alt="Solana mainnet" src="https://img.shields.io/badge/solana-mainnet-05AFFD?style=flat-square&logo=solana&logoColor=white"></a>
  <a href="https://solscan.io/account/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP"><img alt="Program ID" src="https://img.shields.io/badge/program-H1XTqT…C2tP-0A0A0A?style=flat-square"></a>
  <a href="https://app.squads.so/squads/FMjRz9Ksy1r25eP4xKU7uHApZmU8yXxNuWy4FYCp8ycQ/home"><img alt="Squads multisig 2/2" src="https://img.shields.io/badge/upgrades-Squads_2%2F2-006FC7?style=flat-square"></a>
  <img alt="Tests" src="https://img.shields.io/badge/tests-23_passing-12B76A?style=flat-square">
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/badge/license-source--available-5F6B76?style=flat-square"></a>
</p>

<p align="center">
  <a href="https://usedefib.com"><b>usedefib.com</b></a> ·
  <a href="https://solscan.io/account/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP">Solscan</a> ·
  <a href="https://verify.osec.io/status/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP">OtterSec</a> ·
  <a href="#verify-it-yourself">Verify it yourself</a>
</p>

---

**Defib** brings dead pump.fun coins back to life. Trading fees of `$DEFIB` fill an on-chain **charge**. When the
charge is full, the program **discharges**: a dead coin is relaunched as `<Name> Reborn`, the tokens bought at launch
are airdropped to the original coin's top holders, and the new coin gets a **heart**, an on-chain market maker funded by
its own creator fees. 20% of every Reborn's fees buy back and burn `$DEFIB`. Everything below is enforced by this
program; nothing can be withdrawn by anyone.

<a id="how-it-works"></a>
<p align="center"><img alt="How it works: Vote → Charge → Rebirth → Heart" src=".github/assets/how-it-works.png" width="100%"></p>

<details>
<summary>Money flow</summary>

```mermaid
flowchart LR
    A["$DEFIB trading fees"] -->|100%| B(("⚡ Charge"))
    B -->|"charge ≥ threshold"| C["Discharge<br/>pump.fun create + first buy"]
    C --> D["Airdrop<br/>to top holders of the dead coin"]
    C --> E["&lt;Name&gt; Reborn"]
    E -->|"creator fees 80%"| F(("💓 Heart<br/>on-chain MM"))
    E -->|"creator fees 20%"| G["🔥 Buy back & burn $DEFIB"]
    F -->|"dip buys / strength sells"| E
```

</details>

## Program

| | Address |
|---|---|
| **Program ID** | [`H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP`](https://solscan.io/account/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP) (mainnet) |
| **Upgrade authority** | Squads v4 vault [`GpDrKk8Zp3ZN8m6rbp3NEZhdYgVe9Gpb2B5yzki42iKm`](https://solscan.io/account/GpDrKk8Zp3ZN8m6rbp3NEZhdYgVe9Gpb2B5yzki42iKm), multisig [`FMjRz9…8ycQ`](https://app.squads.so/squads/FMjRz9Ksy1r25eP4xKU7uHApZmU8yXxNuWy4FYCp8ycQ/home), **2-of-2** |
| **Charge vault** | [`FSGzD6BrKBU8EjWeUUaSq7csFnoqyHzu3Lqq34sXVpoz`](https://solscan.io/account/FSGzD6BrKBU8EjWeUUaSq7csFnoqyHzu3Lqq34sXVpoz) |
| **Burn vault** | [`FCB2R2WmMJgiEfwG5Rs9pgfv8oqvkvHpvprLQSv4imG5`](https://solscan.io/account/FCB2R2WmMJgiEfwG5Rs9pgfv8oqvkvHpvprLQSv4imG5) |
| **Build status** | [verify.osec.io](https://verify.osec.io/status/H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP) |
| **Stack** | [Pinocchio](https://github.com/anza-xyz/pinocchio) 0.12, SBPF v3, no Anchor |

## Verify it yourself

You don't have to trust us. Rebuild the program from this repository and compare it with what runs on mainnet.

**1. Install the tools** (Docker must be running)
```bash
cargo install solana-verify
```

**2. Hash of the program on mainnet**
```bash
solana-verify get-program-hash -u https://api.mainnet-beta.solana.com H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP
```

**3. Reproducible build of this repository**
```bash
git clone https://github.com/sipLinchik/defib-program && cd defib-program
solana-verify build --library-name defib --base-image solanafoundation/solana-verifiable-build:4.4.2
solana-verify get-executable-hash target/deploy/defib.so
```
The two hashes must be identical.

**4. Or everything in one command**
```bash
solana-verify verify-from-repo -u https://api.mainnet-beta.solana.com \
  --program-id H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP \
  https://github.com/sipLinchik/defib-program --library-name defib \
  --base-image solanafoundation/solana-verifiable-build:4.4.2
```

**5. Who can change it**
```bash
solana program show H1XTqTjK77vksJzKRXPivJMGMfwwPbhHJRRBrFM7C2tP -u mainnet-beta
# Authority: GpDrKk8Zp3ZN8m6rbp3NEZhdYgVe9Gpb2B5yzki42iKm  ← Squads vault, 2 of 2 signatures required
```

## Security

- 🔒 **No withdraw instruction.** SOL and tokens in program accounts can only go into pump.fun / PumpSwap buys, into a
  heart, to airdrop recipients committed by hash, or into a burn.
- 🔑 **Upgrades need 2 of 2 signatures** (Squads v4, project owner + team). Every deployed binary can be checked against
  this repository.
- ⏸️ **The admin can only pause.** The `operator` key can pause/unpause, set the `$DEFIB` mint exactly once, and tune
  parameters only **inside bounds compiled into the program**. Pausing never moves funds.
- 🎯 **Committed results.** The `selector` key names the coin and the airdrop list at `discharge_begin`; the list is
  committed as a hash, and `airdrop` can only follow it. Every recipient must still hold the original coin.
- 🧷 **Fees locked once.** A Reborn's creator-fee sharing is set to heart 80% / burn 20% inside the launch instruction
  and then locked by pump.fun; nobody can redirect it later.
- 🤖 **Permissionless crank.** Charge sync, launch, airdrop, heart ticks and burns can be sent by anyone. The heart
  decides every trade on-chain from reserves, with a cooldown, a 2% slippage guard and the canonical pool enforced.

## Architecture

```mermaid
flowchart LR
    SQ["Squads 2/2"] -.->|upgrade authority| prog
    OP["operator<br/>pause · bounded params"] --> CFG
    SEL["selector<br/>coin + airdrop commit"] --> RB
    CR["anyone<br/>permissionless crank"] -.->|"sync · launch · airdrop · tick · burn"| prog
    subgraph prog["Defib program · H1XTqT…C2tP"]
        CFG[("Config")]
        CH[("Charge vault")] -->|discharge| RB[("Rebirth n<br/>+ Escrow n")]
        HV[("Heart vault<br/>per mint")]
        BV[("Burn vault")]
    end
    RB -->|"create + first buy"| PUMP["pump.fun / PumpSwap"]
    RB -->|"lock fees 80/20"| FEES["pump fees"]
    RB -->|airdrop| HOLD["top holders"]
    FEES -->|80%| HV
    FEES -->|20%| BV
    HV <-->|trades| PUMP
    BV -->|"buy + burn $DEFIB"| PUMP
```

### Instructions

| # | Instruction | Signer | What it does |
|:-:|---|---|---|
| 0 | `initialize` | upgrade authority | config, charge & burn vaults, keys, params |
| 1 | `set_params` | operator | tune parameters within compiled bounds |
| 2 | `set_defib_mint` | operator | once; the buyback target becomes immutable |
| 3 | `set_pause` | operator | stop discharges and heart trades (never moves funds) |
| 4 | `sync_charge` | anyone | account fee inflow, fee-rate EMA, threshold easing |
| 5 | `discharge_begin` | selector | full charge → escrow; commit coin and airdrop hashes |
| 6 | `discharge_launch` | anyone | atomic: create → fee sharing → lock 80/20 → first buy → heart |
| 7 | `airdrop` | anyone | send bought tokens by the committed list |
| 8 | `heart_tick` | anyone | dip buy / strength sell / quiet trade on curve or PumpSwap |
| 9 | `burn_defib` | anyone | burn vault buys `$DEFIB` and burns it |
| 10 | `init_heart` | anyone | heart for any coin whose fees are locked to heart 80 / burn 20 |

### Accounts

| Account | Seeds | Holds |
|---|---|---|
| Config | `["config"]` | keys, params, charge state (threshold, fee EMA), pause flag |
| Charge vault | `["charge"]` | SOL from `$DEFIB` fees |
| Burn vault | `["burn"]` | SOL for `$DEFIB` buyback & burn |
| Rebirth | `["rebirth", n]` | discharge `n`: coin, commitments, status |
| Escrow | `["escrow", n]` | SOL of discharge `n` until launch |
| Heart vault | `["heart", mint]` | the heart's SOL and tokens |
| Heart state | `["heart_state", mint]` | capital, reference price, last trade, buy/sell/burn stats |

The charge threshold adapts to fee flow: `T = clamp(R·W, 0.8·T₀, 1.5·T₀)` within `[t_min, t_max]`, where `R` is an EMA of
fee inflow (20 min half-life) and `W` the target interval (10 min). Parameters were picked by simulation on real
pump.fun trades (`spikes/sim/`).

## Build & test

```bash
cd programs/defib && cargo-build-sbf      # → target/deploy/defib.so
cargo test -p defib                       # unit + LiteSVM tests
```

LiteSVM tests run against the **real mainnet binaries** of pump.fun, pump fees, PumpSwap, Token-2022 and ATA
(`solana program dump` into `../program-fixtures`) and live accounts cloned into `tests/fixtures/`. They include attacks
with foreign keys, forged PDAs, pools and programs, replays and pause.

## License

Source-available for review and verification. See [LICENSE](LICENSE).

<p align="center"><sub>Not financial advice. Memecoins are volatile; only use what you can afford to lose.</sub></p>
