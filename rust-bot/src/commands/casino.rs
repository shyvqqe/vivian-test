use crate::commands::{Context, Error};
use crate::models::MemberRecord;
use crate::store::BotState;
use poise::serenity_prelude::{
    ButtonStyle, CreateActionRow, CreateButton, CreateEmbed, CreateInteractionResponse,
    CreateInteractionResponseMessage,
};
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::HashMap;
use std::time::Duration;

const EMBED_CASINO: u32 = 0xD8A84E;
const EMBED_WIN: u32 = 0x57C785;
const EMBED_LOSS: u32 = 0xE05A6D;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Suit {
    Spades,
    Hearts,
    Diamonds,
    Clubs,
}

impl Suit {
    fn symbol(self) -> &'static str {
        match self {
            Self::Spades => "♠",
            Self::Hearts => "♥",
            Self::Diamonds => "♦",
            Self::Clubs => "♣",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Card {
    rank: u8,
    suit: Suit,
}

impl Card {
    fn label(self) -> String {
        let r = match self.rank {
            14 => "A".to_string(),
            13 => "K".to_string(),
            12 => "Q".to_string(),
            11 => "J".to_string(),
            n => n.to_string(),
        };
        format!("{r}{}", self.suit.symbol())
    }

    fn blackjack_value(self) -> u8 {
        match self.rank {
            14 => 11,
            11..=13 => 10,
            n => n,
        }
    }
}

fn new_shuffled_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(52);
    for suit in [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs] {
        for rank in 2..=14 {
            deck.push(Card { rank, suit });
        }
    }
    deck.shuffle(&mut rand::thread_rng());
    deck
}

fn format_cards(cards: &[Card]) -> String {
    cards
        .iter()
        .map(|c| format!("`{}`", c.label()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn blackjack_score(cards: &[Card]) -> u8 {
    let mut total: u8 = cards.iter().map(|c| c.blackjack_value()).sum();
    let mut aces = cards.iter().filter(|c| c.rank == 14).count();
    while total > 21 && aces > 0 {
        total -= 10;
        aces -= 1;
    }
    total
}

fn evaluate_poker_hand(cards: &[Card]) -> (&'static str, i64) {
    let mut ranks: Vec<u8> = cards.iter().map(|c| c.rank).collect();
    ranks.sort_unstable();
    let is_flush = cards.iter().all(|c| c.suit == cards[0].suit);
    let is_wheel = ranks == [2, 3, 4, 5, 14];
    let is_seq = ranks.windows(2).all(|w| w[1] == w[0] + 1);
    let is_straight = is_wheel || is_seq;

    if is_flush && ranks == [10, 11, 12, 13, 14] {
        return ("Роял-флеш (Royal Flush)", 250);
    }
    if is_flush && is_straight {
        return ("Стрит-флеш (Straight Flush)", 50);
    }

    let mut counts: HashMap<u8, usize> = HashMap::new();
    for &r in &ranks {
        *counts.entry(r).or_insert(0) += 1;
    }
    let mut pairs: Vec<(usize, u8)> = counts.into_iter().map(|(r, c)| (c, r)).collect();
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));

    let pattern: Vec<usize> = pairs.iter().map(|p| p.0).collect();
    match pattern.as_slice() {
        [4, 1] => ("Каре (Four of a Kind)", 25),
        [3, 2] => ("Фулл-хаус (Full House)", 9),
        _ if is_flush => ("Флеш (Flush)", 6),
        _ if is_straight => ("Стрит (Straight)", 4),
        [3, 1, 1] => ("Сет / Тройка (Three of a Kind)", 3),
        [2, 2, 1] => ("Две пары (Two Pair)", 2),
        [2, 1, 1, 1] if pairs[0].1 >= 11 => ("Валеты и выше (Jacks or Better)", 1),
        [2, 1, 1, 1] => ("Младшая пара (без выплаты)", 0),
        _ => ("Старшая карта (без выплаты)", 0),
    }
}

async fn try_place_bet(
    state: &BotState,
    guild_id: &str,
    user_id: &str,
    user_name: &str,
    bet: i64,
) -> Result<(i64, String), String> {
    if bet < 10 {
        return Err("Минимальная ставка — **10** монет.".to_string());
    }
    if bet > 1_000_000 {
        return Err("Максимальная ставка за раз — **1 000 000** монет.".to_string());
    }

    let res = {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.to_string()).or_default();
        let currency = guild.settings.currency_name.clone();
        let member = guild
            .members
            .entry(user_id.to_string())
            .or_insert_with(|| MemberRecord {
                id: user_id.to_string(),
                display_name: user_name.to_string(),
                public_profile: true,
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        if member.balance < bet {
            Err(format!(
                "Недостаточно средств: у вас **{} {currency}**, ставка **{bet} {currency}**.",
                member.balance
            ))
        } else {
            member.balance -= bet;
            Ok((member.balance, currency))
        }
    };

    if res.is_ok() {
        let _ = state.persist().await;
    }
    res
}

async fn credit_winnings(state: &BotState, guild_id: &str, user_id: &str, amount: i64) -> i64 {
    let new_bal = {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.to_string()).or_default();
        let member = guild.members.entry(user_id.to_string()).or_default();
        if amount > 0 {
            member.balance = member.balance.saturating_add(amount);
        }
        member.balance
    };
    if amount > 0 {
        let _ = state.persist().await;
    }
    new_bal
}

fn poker_embed(
    player_name: &str,
    bet: i64,
    currency: &str,
    hand: &[Card],
    held: &[bool; 5],
    finished: bool,
    outcome_text: Option<&str>,
    payout: i64,
    new_balance: Option<i64>,
) -> CreateEmbed {
    let cards_line = hand
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if !finished && held[i] {
                format!("[**`{}`** 🔒]", c.label())
            } else {
                format!("`{}`", c.label())
            }
        })
        .collect::<Vec<_>>()
        .join("  ");

    let (combo_name, est_mult) = evaluate_poker_hand(hand);
    let color = if !finished {
        EMBED_CASINO
    } else if payout > bet {
        EMBED_WIN
    } else if payout == bet {
        EMBED_CASINO
    } else {
        EMBED_LOSS
    };

    let mut desc = format!(
        "**Карты:** {cards_line}\n**Текущая комбинация:** {combo_name}"
    );
    if !finished {
        desc.push_str(&format!(
            "\n\nСтавка: **{bet} {currency}** · Текущий множитель: **{est_mult}x**\n\
             Нажмите на кнопки карт, чтобы удержать (`HOLD`), затем нажмите **Обменять**."
        ));
    } else if let Some(msg) = outcome_text {
        desc.push_str(&format!("\n\n{msg}"));
        if let Some(bal) = new_balance {
            desc.push_str(&format!("\nБаланс: **{bal} {currency}**"));
        }
    }

    CreateEmbed::new()
        .title(format!("Покер · {player_name}"))
        .description(desc)
        .color(color)
}

fn poker_components(hand: &[Card], held: &[bool; 5]) -> Vec<CreateActionRow> {
    let card_buttons: Vec<CreateButton> = hand
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let label = if held[i] {
                format!("HOLD {}", c.label())
            } else {
                format!("{}: {}", i + 1, c.label())
            };
            CreateButton::new(format!("poker_hold_{i}"))
                .label(label)
                .style(if held[i] {
                    ButtonStyle::Success
                } else {
                    ButtonStyle::Secondary
                })
        })
        .collect();

    let action_buttons = vec![
        CreateButton::new("poker_draw")
            .label("Обменять (Draw)")
            .style(ButtonStyle::Primary),
        CreateButton::new("poker_stand")
            .label("Забрать как есть")
            .style(ButtonStyle::Secondary),
    ];

    vec![
        CreateActionRow::Buttons(card_buttons),
        CreateActionRow::Buttons(action_buttons),
    ]
}

#[doc = "Play 5-card Draw Video Poker using your server currency"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn poker(
    ctx: Context<'_>,
    #[description = "Bet amount (min 10)"] bet: i64,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    let currency = match try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet).await {
        Ok((_, curr)) => curr,
        Err(msg) => {
            ctx.say(msg).await?;
            return Ok(());
        }
    };

    let mut deck = new_shuffled_deck();
    let mut hand = [
        deck.pop().unwrap(),
        deck.pop().unwrap(),
        deck.pop().unwrap(),
        deck.pop().unwrap(),
        deck.pop().unwrap(),
    ];
    let mut held = [false; 5];

    let reply = poise::CreateReply::default()
        .embed(poker_embed(
            &ctx.author().name,
            bet,
            &currency,
            &hand,
            &held,
            false,
            None,
            0,
            None,
        ))
        .components(poker_components(&hand, &held));

    let handle = ctx.send(reply).await?;
    let sent_msg = handle.message().await?;

    let mut did_draw = false;
    while let Some(interaction) = sent_msg
        .await_component_interaction(&ctx.serenity_context().shard)
        .author_id(ctx.author().id)
        .timeout(Duration::from_secs(120))
        .await
    {
        let cid = interaction.data.custom_id.as_str();
        if let Some(idx_str) = cid.strip_prefix("poker_hold_") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if idx < 5 {
                    held[idx] = !held[idx];
                }
            }
            let update = CreateInteractionResponseMessage::new()
                .embed(poker_embed(
                    &ctx.author().name,
                    bet,
                    &currency,
                    &hand,
                    &held,
                    false,
                    None,
                    0,
                    None,
                ))
                .components(poker_components(&hand, &held));
            let _ = interaction
                .create_response(ctx.http(), CreateInteractionResponse::UpdateMessage(update))
                .await;
        } else if cid == "poker_draw" || cid == "poker_stand" {
            if cid == "poker_draw" {
                for i in 0..5 {
                    if !held[i] {
                        if let Some(card) = deck.pop() {
                            hand[i] = card;
                        }
                    }
                }
            }
            let (combo, mult) = evaluate_poker_hand(&hand);
            let payout = bet * mult;
            let new_bal = credit_winnings(state, &guild_id, &user_id, payout).await;
            let outcome = if payout > bet {
                format!("Выигрыш: **+{payout} {currency}** ({mult}x — {combo})!")
            } else if payout == bet {
                format!("Возврат ставки: **{payout} {currency}** ({combo}).")
            } else {
                format!("Проигрыш **-{bet} {currency}** ({combo}).")
            };
            let update = CreateInteractionResponseMessage::new()
                .embed(poker_embed(
                    &ctx.author().name,
                    bet,
                    &currency,
                    &hand,
                    &held,
                    true,
                    Some(&outcome),
                    payout,
                    Some(new_bal),
                ))
                .components(vec![]);
            let _ = interaction
                .create_response(ctx.http(), CreateInteractionResponse::UpdateMessage(update))
                .await;
            did_draw = true;
            break;
        }
    }

    if !did_draw {
        let (combo, mult) = evaluate_poker_hand(&hand);
        let payout = bet * mult;
        let new_bal = credit_winnings(state, &guild_id, &user_id, payout).await;
        let outcome = if payout > 0 {
            format!("Время вышло. Засчитана текущая рука: **+{payout} {currency}** ({combo}).")
        } else {
            format!("Время вышло. Проигрыш **-{bet} {currency}** ({combo}).")
        };
        let _ = handle
            .edit(
                ctx,
                poise::CreateReply::default()
                    .embed(poker_embed(
                        &ctx.author().name,
                        bet,
                        &currency,
                        &hand,
                        &held,
                        true,
                        Some(&outcome),
                        payout,
                        Some(new_bal),
                    ))
                    .components(vec![]),
            )
            .await;
    }

    Ok(())
}

fn bj_embed(
    player_name: &str,
    bet: i64,
    currency: &str,
    player: &[Card],
    dealer: &[Card],
    reveal_dealer: bool,
    status_line: Option<&str>,
    color: u32,
) -> CreateEmbed {
    let p_score = blackjack_score(player);
    let dealer_view = if reveal_dealer {
        format!("{} (**{}**)", format_cards(dealer), blackjack_score(dealer))
    } else if !dealer.is_empty() {
        format!("`{}` `??`", dealer[0].label())
    } else {
        String::new()
    };

    let mut desc = format!(
        "**Ваши карты:** {} (**{p_score}**)\n**Карты дилера:** {dealer_view}\n**Ставка:** {bet} {currency}",
        format_cards(player)
    );
    if let Some(line) = status_line {
        desc.push_str(&format!("\n\n{line}"));
    }

    CreateEmbed::new()
        .title(format!("Блэкджек (21) · {player_name}"))
        .description(desc)
        .color(color)
}

fn bj_components(can_double: bool) -> Vec<CreateActionRow> {
    vec![CreateActionRow::Buttons(vec![
        CreateButton::new("bj_hit")
            .label("Ещё (Hit)")
            .style(ButtonStyle::Primary),
        CreateButton::new("bj_stand")
            .label("Хватит (Stand)")
            .style(ButtonStyle::Success),
        CreateButton::new("bj_double")
            .label("Удвоить (2x)")
            .style(ButtonStyle::Secondary)
            .disabled(!can_double),
    ])]
}

#[doc = "Play Blackjack (21) with Hit, Stand, and Double Down"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn blackjack(
    ctx: Context<'_>,
    #[description = "Bet amount (min 10)"] bet: i64,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    let (remaining_bal, currency) =
        match try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet).await {
            Ok(v) => v,
            Err(msg) => {
                ctx.say(msg).await?;
                return Ok(());
            }
        };

    let mut deck = new_shuffled_deck();
    let mut player = vec![deck.pop().unwrap(), deck.pop().unwrap()];
    let mut dealer = vec![deck.pop().unwrap(), deck.pop().unwrap()];
    let mut active_bet = bet;

    let p0 = blackjack_score(&player);
    let d0 = blackjack_score(&dealer);
    if p0 == 21 {
        let (payout, line, color) = if d0 == 21 {
            (
                active_bet,
                format!("Ничья — у обоих Blackjack! Возврат **{active_bet} {currency}**."),
                EMBED_CASINO,
            )
        } else {
            let win = active_bet + (active_bet * 3) / 2;
            (
                win,
                format!("BLACKJACK! Выигрыш **+{win} {currency}**!"),
                EMBED_WIN,
            )
        };
        let bal = credit_winnings(state, &guild_id, &user_id, payout).await;
        let full = format!("{line}\nБаланс: **{bal} {currency}**");
        ctx.send(poise::CreateReply::default().embed(bj_embed(
            &ctx.author().name,
            active_bet,
            &currency,
            &player,
            &dealer,
            true,
            Some(&full),
            color,
        )))
        .await?;
        return Ok(());
    }

    let can_double = remaining_bal >= bet;
    let reply = poise::CreateReply::default()
        .embed(bj_embed(
            &ctx.author().name,
            active_bet,
            &currency,
            &player,
            &dealer,
            false,
            None,
            EMBED_CASINO,
        ))
        .components(bj_components(can_double));

    let handle = ctx.send(reply).await?;
    let sent_msg = handle.message().await?;

    let mut resolved = false;
    while let Some(interaction) = sent_msg
        .await_component_interaction(&ctx.serenity_context().shard)
        .author_id(ctx.author().id)
        .timeout(Duration::from_secs(120))
        .await
    {
        let cid = interaction.data.custom_id.as_str();
        let mut finish_now = false;

        if cid == "bj_hit" {
            if let Some(c) = deck.pop() {
                player.push(c);
            }
            if blackjack_score(&player) >= 21 {
                finish_now = true;
            }
        } else if cid == "bj_double" && player.len() == 2 {
            if try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet)
                .await
                .is_ok()
            {
                active_bet += bet;
                if let Some(c) = deck.pop() {
                    player.push(c);
                }
                finish_now = true;
            }
        } else if cid == "bj_stand" {
            finish_now = true;
        }

        if !finish_now {
            let update = CreateInteractionResponseMessage::new()
                .embed(bj_embed(
                    &ctx.author().name,
                    active_bet,
                    &currency,
                    &player,
                    &dealer,
                    false,
                    None,
                    EMBED_CASINO,
                ))
                .components(bj_components(false));
            let _ = interaction
                .create_response(ctx.http(), CreateInteractionResponse::UpdateMessage(update))
                .await;
        } else {
            let p_score = blackjack_score(&player);
            if p_score <= 21 {
                while blackjack_score(&dealer) < 17 {
                    if let Some(c) = deck.pop() {
                        dealer.push(c);
                    } else {
                        break;
                    }
                }
            }
            let d_score = blackjack_score(&dealer);
            let (payout, msg, color) = if p_score > 21 {
                (0, format!("Перебор ({p_score})! Проигрыш **-{active_bet} {currency}**."), EMBED_LOSS)
            } else if d_score > 21 || p_score > d_score {
                let win = active_bet * 2;
                (win, format!("Победа! Выигрыш **+{win} {currency}**."), EMBED_WIN)
            } else if p_score == d_score {
                (active_bet, format!("Ничья (Push). Возврат **{active_bet} {currency}**."), EMBED_CASINO)
            } else {
                (0, format!("Дилер старше ({d_score} против {p_score}). Проигрыш **-{active_bet} {currency}**."), EMBED_LOSS)
            };
            let bal = credit_winnings(state, &guild_id, &user_id, payout).await;
            let full = format!("{msg}\nБаланс: **{bal} {currency}**");
            let update = CreateInteractionResponseMessage::new()
                .embed(bj_embed(
                    &ctx.author().name,
                    active_bet,
                    &currency,
                    &player,
                    &dealer,
                    true,
                    Some(&full),
                    color,
                ))
                .components(vec![]);
            let _ = interaction
                .create_response(ctx.http(), CreateInteractionResponse::UpdateMessage(update))
                .await;
            resolved = true;
            break;
        }
    }

    if !resolved {
        let p_score = blackjack_score(&player);
        if p_score <= 21 {
            while blackjack_score(&dealer) < 17 {
                if let Some(c) = deck.pop() {
                    dealer.push(c);
                } else {
                    break;
                }
            }
        }
        let d_score = blackjack_score(&dealer);
        let (payout, msg, color) = if p_score > 21 {
            (0, format!("Таймаут: перебор ({p_score}). Проигрыш **-{active_bet} {currency}**."), EMBED_LOSS)
        } else if d_score > 21 || p_score > d_score {
            (active_bet * 2, format!("Таймаут (авто-Stand): Победа **+{} {currency}**.", active_bet * 2), EMBED_WIN)
        } else if p_score == d_score {
            (active_bet, format!("Таймаут (авто-Stand): Ничья, возврат **{active_bet} {currency}**."), EMBED_CASINO)
        } else {
            (0, format!("Таймаут (авто-Stand): Проигрыш **-{active_bet} {currency}**."), EMBED_LOSS)
        };
        let bal = credit_winnings(state, &guild_id, &user_id, payout).await;
        let full = format!("{msg}\nБаланс: **{bal} {currency}**");
        let _ = handle
            .edit(
                ctx,
                poise::CreateReply::default()
                    .embed(bj_embed(
                        &ctx.author().name,
                        active_bet,
                        &currency,
                        &player,
                        &dealer,
                        true,
                        Some(&full),
                        color,
                    ))
                    .components(vec![]),
            )
            .await;
    }

    Ok(())
}

fn spin_reel() -> (&'static str, i64) {
    let roll: u8 = rand::thread_rng().gen_range(0..100);
    match roll {
        0..=5 => ("7️⃣", 20),
        6..=15 => ("💎", 10),
        16..=32 => ("🔔", 6),
        33..=60 => ("🍋", 4),
        _ => ("🍒", 3),
    }
}

#[doc = "Spin the Vivian slot machine with your daily currency"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn slots(
    ctx: Context<'_>,
    #[description = "Bet amount (min 10)"] bet: i64,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    let currency = match try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet).await {
        Ok((_, curr)) => curr,
        Err(msg) => {
            ctx.say(msg).await?;
            return Ok(());
        }
    };

    let (s1, m1) = spin_reel();
    let (s2, _) = spin_reel();
    let (s3, _) = spin_reel();

    let (payout, note, color) = if s1 == s2 && s2 == s3 {
        let win = bet * m1;
        (win, format!("ДЖЕКПОТ! 3x {s1} -> **+{win} {currency}** ({m1}x)"), EMBED_WIN)
    } else if s1 == s2 || s2 == s3 || s1 == s3 {
        let win = bet + bet / 2;
        (win, format!("Два совпадения! Выигрыш **+{win} {currency}** (1.5x)"), EMBED_WIN)
    } else {
        (0, format!("Мимо! Проигрыш **-{bet} {currency}**"), EMBED_LOSS)
    };

    let new_bal = credit_winnings(state, &guild_id, &user_id, payout).await;
    let embed = CreateEmbed::new()
        .title(format!("Слоты · {}", ctx.author().name))
        .description(format!(
            "**[ {s1} | {s2} | {s3} ]**\n\n{note}\nБаланс: **{new_bal} {currency}**"
        ))
        .color(color);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[derive(Debug, poise::ChoiceParameter)]
pub enum RouletteBet {
    #[name = "red"]
    Red,
    #[name = "black"]
    Black,
    #[name = "even"]
    Even,
    #[name = "odd"]
    Odd,
    #[name = "low_1_18"]
    Low,
    #[name = "high_19_36"]
    High,
    #[name = "zero"]
    Zero,
    #[name = "number"]
    Number,
}

fn is_red_pocket(n: u8) -> bool {
    matches!(
        n,
        1 | 3 | 5 | 7 | 9 | 12 | 14 | 16 | 18 | 19 | 21 | 23 | 25 | 27 | 30 | 32 | 34 | 36
    )
}

#[doc = "Bet on European Roulette (red/black/even/odd/1-18/19-36 or exact number 0-36)"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn roulette(
    ctx: Context<'_>,
    #[description = "Bet amount (min 10)"] bet: i64,
    #[description = "Bet type"] choice: RouletteBet,
    #[description = "Exact pocket 0..36 (when choice is number)"] number: Option<u8>,
) -> Result<(), Error> {
    if matches!(choice, RouletteBet::Number) {
        let Some(num) = number else {
            ctx.say("Укажи точное число от `0` до `36` в параметре `number`.").await?;
            return Ok(());
        };
        if num > 36 {
            ctx.say("Число рулетки должно быть от `0` до `36`.").await?;
            return Ok(());
        }
    }

    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    let currency = match try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet).await {
        Ok((_, curr)) => curr,
        Err(msg) => {
            ctx.say(msg).await?;
            return Ok(());
        }
    };

    let pocket: u8 = rand::thread_rng().gen_range(0..=36);
    let pocket_color = if pocket == 0 {
        "🟢 Зеро"
    } else if is_red_pocket(pocket) {
        "🔴 Красное"
    } else {
        "⚫ Чёрное"
    };

    let mult = match choice {
        RouletteBet::Red if pocket != 0 && is_red_pocket(pocket) => 2,
        RouletteBet::Black if pocket != 0 && !is_red_pocket(pocket) => 2,
        RouletteBet::Even if pocket != 0 && pocket % 2 == 0 => 2,
        RouletteBet::Odd if pocket % 2 == 1 => 2,
        RouletteBet::Low if (1..=18).contains(&pocket) => 2,
        RouletteBet::High if (19..=36).contains(&pocket) => 2,
        RouletteBet::Zero if pocket == 0 => 36,
        RouletteBet::Number if Some(pocket) == number => 36,
        _ => 0,
    };

    let payout = bet * mult;
    let new_bal = credit_winnings(state, &guild_id, &user_id, payout).await;
    let (line, color) = if payout > 0 {
        (format!("Победа! Выигрыш **+{payout} {currency}** ({mult}x)"), EMBED_WIN)
    } else {
        (format!("Мимо! Проигрыш **-{bet} {currency}**"), EMBED_LOSS)
    };

    let embed = CreateEmbed::new()
        .title(format!("Рулетка · {}", ctx.author().name))
        .description(format!(
            "Выпало: **{pocket}** ({pocket_color})\n\n{line}\nБаланс: **{new_bal} {currency}**"
        ))
        .color(color);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[derive(Debug, poise::ChoiceParameter)]
pub enum CoinSide {
    #[name = "heads"]
    Heads,
    #[name = "tails"]
    Tails,
}

#[doc = "Flip a coin to double your daily currency"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn coinflip(
    ctx: Context<'_>,
    #[description = "Bet amount (min 10)"] bet: i64,
    #[description = "Heads or Tails"] side: CoinSide,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    let currency = match try_place_bet(state, &guild_id, &user_id, &ctx.author().name, bet).await {
        Ok((_, curr)) => curr,
        Err(msg) => {
            ctx.say(msg).await?;
            return Ok(());
        }
    };

    let rolled_heads: bool = rand::thread_rng().gen_bool(0.5);
    let won = matches!(
        (&side, rolled_heads),
        (CoinSide::Heads, true) | (CoinSide::Tails, false)
    );
    let payout = if won { bet * 2 } else { 0 };
    let new_bal = credit_winnings(state, &guild_id, &user_id, payout).await;

    let side_label = if rolled_heads { "Орёл" } else { "Решка" };
    let (line, color) = if won {
        (format!("Победа! **+{payout} {currency}**"), EMBED_WIN)
    } else {
        (format!("Не повезло: **-{bet} {currency}**"), EMBED_LOSS)
    };

    let embed = CreateEmbed::new()
        .title(format!("Монетка · {}", ctx.author().name))
        .description(format!(
            "Выпало: **{side_label}**\n\n{line}\nБаланс: **{new_bal} {currency}**"
        ))
        .color(color);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}
