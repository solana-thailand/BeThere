//! Test world: the real bethere-escrow program (its built .so) plus the
//! turnout program, in one quasar-svm with a committed account store.
//!
//! Happy paths go through the escrow's own instructions, so the deposit
//! accounts the market reads are the escrow's real output, not hand-built
//! bytes. Attacks then forge or reuse those accounts.
#![allow(dead_code)]

use {
    quasar_svm::{Account, Instruction, Pubkey, QuasarSvm},
    solana_instruction::AccountMeta,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

/// Must equal `declare_id!` in ../src/lib.rs and in bethere-escrow/src/lib.rs;
/// tests/escrow_view.rs checks both against the source text.
pub const TURNOUT_ID: &str = "6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX";
pub const ESCROW_ID: &str = "C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T";
pub const TURNOUT: Pubkey = Pubkey::from_str_const(TURNOUT_ID);
pub const ESCROW: Pubkey = Pubkey::from_str_const(ESCROW_ID);
pub const TOKEN: Pubkey = quasar_svm::SPL_TOKEN_PROGRAM_ID;
pub const SYSTEM: Pubkey = quasar_svm::system_program::ID;
pub const RENT: Pubkey = quasar_svm::solana_sdk_ids::sysvar::rent::ID;

pub const ORGANIZER: Pubkey = Pubkey::new_from_array([1; 32]);
pub const MINT: Pubkey = Pubkey::new_from_array([3; 32]);
pub const CREATOR: Pubkey = Pubkey::new_from_array([9; 32]);

pub const DEPOSIT: u64 = 15_000_000; // 15 test USDC, 6 decimals
pub const T0: i64 = 1_800_000_000;
pub const EVENT_END: i64 = T0 + 10_000;
pub const REFUND_DEADLINE: i64 = EVENT_END + 7 * 24 * 3600;
pub const CLOSE_TS: i64 = T0 + 5_000;
pub const RESOLVE_WINDOW: i64 = 3 * 24 * 3600;

// Turnout error codes (src/errors.rs).
pub const E_INVALID_THRESHOLD: u32 = 100;
pub const E_INVALID_CLOSE_TIME: u32 = 101;
pub const E_BETTING_CLOSED: u32 = 102;
pub const E_MARKET_NOT_OPEN: u32 = 103;
pub const E_INVALID_AMOUNT: u32 = 104;
pub const E_INVALID_SIDE: u32 = 105;
pub const E_ORGANIZER_CANNOT_BET: u32 = 106;
pub const E_EVENT_NOT_ENDED: u32 = 107;
pub const E_RESOLVE_WINDOW_CLOSED: u32 = 108;
pub const E_WRONG_EVENT: u32 = 109;
pub const E_WRONG_DEPOSIT_ADDRESS: u32 = 110;
pub const E_DUPLICATE_OR_UNORDERED: u32 = 111;
pub const E_DEPOSITOR_COUNT_MISMATCH: u32 = 112;
pub const E_ALREADY_CLAIMED: u32 = 115;
pub const E_VOID_NOT_ALLOWED: u32 = 116;
pub const E_NOT_SETTLED: u32 = 114;

/// The .so under test. TURNOUT_SO / ESCROW_SO override the defaults that
/// scripts/test.sh fills: the freshly built v3 turnout program and the
/// escrow binary dumped from devnet (the bytes the market really reads).
fn elf(var: &str, default: &str) -> Vec<u8> {
    let path = std::env::var(var).unwrap_or_else(|_| default.to_string());
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!("{path}: {e}. Run bethere-turnout/scripts/test.sh, which builds and fetches both")
    })
}

pub fn custom(code: u32) -> quasar_svm::ProgramError {
    quasar_svm::ProgramError::Custom(code)
}

/// The runtime's IllegalOwner, as quasar-svm reports it: Quasar's
/// `Account<T>` owner check fails before any of our code runs.
pub fn illegal_owner() -> quasar_svm::ProgramError {
    quasar_svm::ProgramError::Runtime("IllegalOwner".into())
}

pub fn key(seed: u8, n: u8) -> Pubkey {
    let mut b = [seed; 32];
    b[31] = n;
    Pubkey::new_from_array(b)
}

pub fn pda(seeds: &[&[u8]], program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(seeds, program).0
}

pub fn escrow_pda(event_id: u64) -> Pubkey {
    pda(
        &[b"escrow", ORGANIZER.as_ref(), &event_id.to_le_bytes()],
        &ESCROW,
    )
}

pub fn deposit_pda(escrow: &Pubkey, attendee: &Pubkey) -> Pubkey {
    pda(&[b"deposit", escrow.as_ref(), attendee.as_ref()], &ESCROW)
}

pub fn market_pda(escrow: &Pubkey, threshold_bps: u16) -> Pubkey {
    pda(
        &[
            b"market",
            CREATOR.as_ref(),
            escrow.as_ref(),
            &threshold_bps.to_le_bytes(),
        ],
        &TURNOUT,
    )
}

pub fn vault_pda(market: &Pubkey) -> Pubkey {
    pda(&[b"vault", market.as_ref()], &TURNOUT)
}

pub fn position_pda(market: &Pubkey, bettor: &Pubkey) -> Pubkey {
    pda(&[b"position", market.as_ref(), bettor.as_ref()], &TURNOUT)
}

pub fn w(k: Pubkey) -> AccountMeta {
    AccountMeta::new(k, false)
}
pub fn r(k: Pubkey) -> AccountMeta {
    AccountMeta::new_readonly(k, false)
}
pub fn s(k: Pubkey) -> AccountMeta {
    AccountMeta::new(k, true)
}

pub fn ix(program: Pubkey, accounts: Vec<AccountMeta>, data: Vec<u8>) -> Instruction {
    Instruction {
        program_id: program,
        accounts,
        data,
    }
}

pub struct World {
    pub svm: QuasarSvm,
}

impl World {
    pub fn new() -> Self {
        let mut svm = QuasarSvm::new()
            .with_program(
                &ESCROW,
                &elf("ESCROW_SO", "target/bethere_escrow.devnet.so"),
            )
            .with_program(&TURNOUT, &elf("TURNOUT_SO", "target/bethere_turnout.so"))
            .with_token_program();
        svm.warp_to_timestamp(T0);
        svm.set_account(quasar_svm::token::create_keyed_mint_account(
            &MINT,
            &Mint {
                mint_authority: Some(ORGANIZER).into(),
                supply: 1_000_000_000_000,
                decimals: 6,
                is_initialized: true,
                freeze_authority: None.into(),
            },
        ));
        for k in [ORGANIZER, CREATOR] {
            svm.airdrop(&k, 10_000_000_000);
        }
        World { svm }
    }

    /// A wallet with SOL and a token account holding `amount` test USDC.
    pub fn wallet(&mut self, who: Pubkey, amount: u64) -> Pubkey {
        self.svm.airdrop(&who, 10_000_000_000);
        let ta = ta_of(&who);
        self.svm
            .set_account(quasar_svm::token::create_keyed_token_account(
                &ta,
                &TokenAccount {
                    mint: MINT,
                    owner: who,
                    amount,
                    state: AccountState::Initialized,
                    ..TokenAccount::default()
                },
            ));
        ta
    }

    /// Process one instruction. quasar-svm commits only accounts it was
    /// given, so an account the instruction creates (a PDA not in the store
    /// yet) is passed in as an empty system account.
    pub fn run(&mut self, i: &Instruction) -> quasar_svm::ExecutionResult {
        let fixed = [TURNOUT, ESCROW, TOKEN, SYSTEM, RENT];
        let missing: Vec<Account> = i
            .accounts
            .iter()
            .filter(|m| !fixed.contains(&m.pubkey) && self.svm.get_account(&m.pubkey).is_none())
            .map(|m| Account {
                address: m.pubkey,
                lamports: 0,
                data: vec![],
                owner: SYSTEM,
                executable: false,
            })
            .collect();
        self.svm.process_instruction(i, &missing)
    }

    pub fn balance(&self, ta: &Pubkey) -> u64 {
        let a = self.svm.get_account(ta).expect("token account");
        TokenAccount::unpack(&a.data).unwrap().amount
    }

    pub fn account(&self, k: &Pubkey) -> Account {
        self.svm
            .get_account(k)
            .unwrap_or_else(|| panic!("no account {k}"))
    }

    // ---- bethere-escrow, through its real instructions ----

    pub fn escrow_create(&mut self, event_id: u64) -> Pubkey {
        let escrow = escrow_pda(event_id);
        let vault = key(60, event_id as u8);
        self.svm
            .set_account(quasar_svm::token::create_keyed_token_account(
                &vault,
                &TokenAccount {
                    mint: MINT,
                    owner: escrow,
                    amount: 0,
                    state: AccountState::Initialized,
                    ..TokenAccount::default()
                },
            ));
        let mut data = vec![0];
        data.extend(event_id.to_le_bytes());
        data.extend(DEPOSIT.to_le_bytes());
        data.extend(EVENT_END.to_le_bytes());
        data.extend(REFUND_DEADLINE.to_le_bytes());
        let res = self.run(&ix(
            ESCROW,
            vec![
                s(ORGANIZER),
                w(escrow),
                r(MINT),
                w(vault),
                r(RENT),
                r(TOKEN),
                r(SYSTEM),
            ],
            data,
        ));
        res.expect("escrow create_event");
        escrow
    }

    pub fn escrow_vault(&self, event_id: u64) -> Pubkey {
        key(60, event_id as u8)
    }

    pub fn escrow_deposit(&mut self, event_id: u64, attendee: Pubkey) -> Pubkey {
        let escrow = escrow_pda(event_id);
        let ta = self.wallet(attendee, DEPOSIT);
        let dep = deposit_pda(&escrow, &attendee);
        let mut data = vec![1];
        data.extend(event_id.to_le_bytes());
        let res = self.run(&ix(
            ESCROW,
            vec![
                s(attendee),
                w(escrow),
                r(MINT),
                w(dep),
                w(ta),
                w(self.escrow_vault(event_id)),
                r(RENT),
                r(TOKEN),
                r(SYSTEM),
            ],
            data,
        ));
        res.expect("escrow deposit");
        dep
    }

    pub fn escrow_check_in(&mut self, event_id: u64, deposit: Pubkey) {
        let mut data = vec![2];
        data.extend(event_id.to_le_bytes());
        let res = self.run(&ix(
            ESCROW,
            vec![s(ORGANIZER), r(escrow_pda(event_id)), w(deposit)],
            data,
        ));
        res.expect("escrow mark_checked_in");
    }

    /// An escrow event with `n` depositors, the first `checked_in` checked in.
    /// Returns (escrow, deposit accounts sorted by attendee).
    pub fn escrow_event(&mut self, event_id: u64, n: u8, checked_in: u8) -> (Pubkey, Vec<Pubkey>) {
        let escrow = self.escrow_create(event_id);
        let mut deps = Vec::new();
        for i in 0..n {
            let attendee = key(100 + event_id as u8, i);
            let d = self.escrow_deposit(event_id, attendee);
            if i < checked_in {
                self.escrow_check_in(event_id, d);
            }
            deps.push((attendee, d));
        }
        deps.sort_by_key(|a| a.0.to_bytes());
        (escrow, deps.into_iter().map(|(_, d)| d).collect())
    }

    // ---- bethere-turnout ----

    pub fn create_market_ix(
        &self,
        escrow: Pubkey,
        threshold_bps: u16,
        close_ts: i64,
    ) -> Instruction {
        let market = market_pda(&escrow, threshold_bps);
        let mut data = vec![0];
        data.extend(threshold_bps.to_le_bytes());
        data.extend(close_ts.to_le_bytes());
        ix(
            TURNOUT,
            vec![
                s(CREATOR),
                r(escrow),
                w(market),
                r(MINT),
                w(vault_pda(&market)),
                r(RENT),
                r(TOKEN),
                r(SYSTEM),
            ],
            data,
        )
    }

    pub fn create_market(&mut self, escrow: Pubkey, threshold_bps: u16) -> Pubkey {
        let i = self.create_market_ix(escrow, threshold_bps, CLOSE_TS);
        let res = self.run(&i);
        res.expect("create_market");
        market_pda(&escrow, threshold_bps)
    }

    pub fn bet(
        &mut self,
        market: Pubkey,
        escrow: Pubkey,
        bettor: Pubkey,
        side: u8,
        amount: u64,
    ) -> quasar_svm::ExecutionResult {
        let mut data = vec![1, side];
        data.extend(amount.to_le_bytes());
        let i = ix(
            TURNOUT,
            vec![
                s(bettor),
                w(market),
                r(escrow),
                w(position_pda(&market, &bettor)),
                r(MINT),
                w(ta_of(&bettor)),
                w(vault_pda(&market)),
                r(RENT),
                r(TOKEN),
                r(SYSTEM),
            ],
            data,
        );
        self.run(&i)
    }

    pub fn resolve_ix(
        &self,
        market: Pubkey,
        escrow: Pubkey,
        deposits: &[Pubkey],
        partial: bool,
    ) -> Instruction {
        let mut metas = vec![w(market), r(escrow)];
        metas.extend(deposits.iter().map(|d| r(*d)));
        ix(TURNOUT, metas, vec![if partial { 3 } else { 2 }])
    }

    pub fn resolve(
        &mut self,
        market: Pubkey,
        escrow: Pubkey,
        deposits: &[Pubkey],
    ) -> quasar_svm::ExecutionResult {
        let i = self.resolve_ix(market, escrow, deposits, false);
        self.run(&i)
    }

    pub fn resolve_partial(
        &mut self,
        market: Pubkey,
        escrow: Pubkey,
        deposits: &[Pubkey],
    ) -> quasar_svm::ExecutionResult {
        let i = self.resolve_ix(market, escrow, deposits, true);
        self.run(&i)
    }

    pub fn claim(&mut self, market: Pubkey, bettor: Pubkey) -> quasar_svm::ExecutionResult {
        let i = ix(
            TURNOUT,
            vec![
                s(bettor),
                r(market),
                w(position_pda(&market, &bettor)),
                r(MINT),
                w(ta_of(&bettor)),
                w(vault_pda(&market)),
                r(TOKEN),
            ],
            vec![4],
        );
        self.run(&i)
    }

    pub fn void(&mut self, market: Pubkey) -> quasar_svm::ExecutionResult {
        self.run(&ix(TURNOUT, vec![w(market)], vec![5]))
    }

    pub fn market(&self, market: &Pubkey) -> MarketView {
        MarketView::parse(&self.account(market).data)
    }
}

pub fn ta_of(who: &Pubkey) -> Pubkey {
    pda(&[b"test-ta", who.as_ref()], &SYSTEM)
}

/// Byte view of `Market` (src/state.rs), parsed by hand so a layout change
/// shows up as a test failure here.
#[derive(Debug)]
pub struct MarketView {
    pub threshold_bps: u16,
    pub yes_pool: u64,
    pub no_pool: u64,
    pub status: u8,
    pub tally_count: u32,
    pub tally_checked_in: u32,
}

pub const MARKET_LEN: usize = 255;

impl MarketView {
    pub fn parse(d: &[u8]) -> Self {
        assert_eq!(d.len(), MARKET_LEN, "Market layout changed");
        assert_eq!(d[0], 1, "Market discriminator");
        let u64_at = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
        let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        MarketView {
            threshold_bps: u16::from_le_bytes([d[130], d[131]]),
            yes_pool: u64_at(156),
            no_pool: u64_at(164),
            status: d[172],
            tally_count: u32_at(181),
            tally_checked_in: u32_at(185),
        }
    }
}

pub const OPEN: u8 = 0;
pub const RESOLVED_YES: u8 = 1;
pub const RESOLVED_NO: u8 = 2;
pub const VOID: u8 = 3;
