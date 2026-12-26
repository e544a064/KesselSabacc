# Kessel Sabacc rules as implemented

Source: Kessel Sabacc Rules v4 (Hyperspace Props) with the v3 reading of Markdown, plus the
house clarifications agreed for this project. `crates/kessel-core` is the normative
implementation; this file explains it for players and reviewers.

## Components

- 44 cards, two families (Sand and Blood). Each family has 22 cards:
  - 3 copies of each number 1-6 (18 cards)
  - 3 Imposters
  - 1 Sylop
- 2-4 players, each seat is a human or a bot (host's choice before the game).
- Each player starts with 4-8 chips (host's choice, default 6).
- 16 Shift Tokens. Before round 1 every player secretly drafts **3 different tokens**.
  Different players may draft the same token types. A token is **single use for the whole
  game** (it is spent when played, not refreshed between rounds).
- Buying in with credits is cosmetic: the pot shown at the table is `buy_in * seats`
  (buy-in 100 credits by default) and goes to the game winner.

## Hand ranking

At reveal every card gets an effective value, then the hand is classified:

1. **Pure Sabacc**: two Sylops. Counts as the pair 0/0.
2. **Sabacc (a pair)**: both effective values are equal.
   - A Sylop normally copies the value of the other card, so Sylop + N is a pair of N.
   - Two Imposters that resolve to the same die value are a pair.
3. **Non-Sabacc**: effective values differ. Hand value is the difference `high - low`.

Pairs always beat non-pairs, even a pair of sixes against a 1/2. Ordering:

- Pairs: lower pair value is stronger. Pure (0) first, then 1/1, 2/2, 3/3, 4/4, 5/5, 6/6.
  - **Cook the Books** inverts the pair order: 6/6 is best and Pure is worst. Pairs still
    beat non-pairs.
  - **Prime Sabacc** promotes the chosen pair value to the top of the pair order, below
    Pure while Pure is ranked first (normal order: `0, prime, 1, 2, ...` without the prime,
    with 1/1 displaced from the top). Under Cook the Books the prime is inserted at the very
    front, since Pure is last there. A second Prime Sabacc overrides the first.
- Non-pairs: smaller difference wins. Equal difference is broken by the lower cards
  (equivalently the lower sum): 2/3 (difference 1) beats 1/4 (difference 3); 1/3 beats 2/4
  (both difference 2). For 1-6 cards, equal difference and equal low card means identical
  hands.
- Equal strength ties. Tied players all win: each gets their own hand pot back and pays no
  tax. Everyone else is taxed normally.

### Markdown

Until the next reveal every Sylop counts as **0**:

- Sylop + number N is **not** a pair. Its difference is N (low 0, high N), it is taxed N if
  it loses, and among non-pairs it ties on difference with N/2N-style hands but wins the
  low-card tie-break because its low card is 0.
- Sylop + Sylop is 0/0: still Pure Sabacc and still the best pair.

### Imposters, Major Fraud, dice

- Major Fraud active: every Imposter counts as 6 and **no dice are rolled** for them.
- Otherwise, at reveal each Imposter gets its own roll of two six-sided dice, in reveal
  order (starting player first, clockwise; Sand before Blood for a player with two
  Imposters). The owner picks one of the two values. Rolls and choices are public.
- A Sylop paired with an Imposter copies the Imposter's chosen value.

### Combined effects (precedence)

The pair order is built from one rule, so combinations stay deterministic:

1. Start with `[0, 1, 2, 3, 4, 5, 6]`, or `[6, 5, 4, 3, 2, 1, 0]` if Cook the Books is active.
2. If Prime Sabacc is active (value `p` in 1-6): remove `p` from that list, then insert it
   after Pure if Pure is currently first, otherwise at the very front.
3. A hand's pair strength is its position in that list (higher = stronger).

| Effects active | Pair order, strongest first |
| --- | --- |
| none | 0, 1, 2, 3, 4, 5, 6 |
| Markdown | 0, 1, 2, 3, 4, 5, 6 (Sylop+N is no longer a pair) |
| Cook the Books | 6, 5, 4, 3, 2, 1, 0 |
| Prime 3 | 0, 3, 1, 2, 4, 5, 6 |
| Cook + Prime 3 | 3, 6, 5, 4, 2, 1, 0 |
| Markdown + Cook | 6, 5, 4, 3, 2, 1, 0 (Pure is 0/0 and last) |
| Markdown + Prime 3 | 0, 3, 1, 2, 4, 5, 6 |
| Markdown + Cook + Prime 3 | 3, 6, 5, 4, 2, 1, 0 |

Markdown and Cook the Books never reorder non-pairs differently: non-pairs are always
ranked by difference, then low cards.

## Round structure

- Every round each active player takes **3 turns**, in clockwise seat order, starting from
  the round's starting player. The starting player rotates one active seat clockwise each
  round (seat 0 starts round 1).
- **Early reveal variant** (lobby option, default off): if every active player chooses
  Stand in one full cycle of turns (no draw in between), the round reveals immediately.
  Forced Stands count. A draw resets the count.

### A turn

1. Optionally play **one** Shift Token that you still hold. It resolves immediately, then
   you must still Draw or Stand. You cannot play a second token that turn.
2. **Draw** (costs 1 chip, or 0 with Free Draw): take the top card of either face-down draw
   pile or either face-up discard pile, then discard either that card or the card of the
   same family from your hand. You always end with one Sand and one Blood card. Discards go
   on top of that family's discard pile, face up.
   - Chips paid go into your own hand pot for the round.
   - With 0 chips you cannot pay to draw (but Free Draw or Refund can make a draw possible).
3. **Stand**: do nothing this turn. Your "in Stand" status becomes true.

The 1-chip fee is charged when the draw starts; the turn ends after the discard choice.

### In Stand

A player is "in Stand" when their most recent action this round was Stand (voluntary or
forced by Embargo). Drawing again clears it. It resets for everyone at the start of each
round. Embargo-forced Stands count as in Stand.

## Shift tokens

Played tokens are public and spent for the rest of the game. Tokens have **no extra
precondition**: they can always be played (when it is your turn and you have not played a
token yet) even if their effect currently does nothing.

| Token | Type | Effect |
| --- | --- | --- |
| Free Draw | Stock | This turn's draw costs 0 chips. Wasted if you Stand. |
| Refund | Stock | Return up to 2 chips from your own hand pot to your stock. |
| Extra Refund | Stock | Return up to 3 chips from your own hand pot to your stock. |
| Embezzlement | Stock | For each other player, take 1 chip from their hand pot (if any) and add it to yours. |
| General Tariff | Tax | Every other player loses 1 chip from stock (floored at 0). |
| Target Tariff | Tax | Choose another player; they lose 2 chips from stock. |
| General Audit | Tax | Every other player who is in Stand loses 2 chips from stock. |
| Target Audit | Tax | Choose another player who is in Stand; they lose 3 chips from stock. |
| Markdown | Fix | Sylop counts as 0 until the next reveal (see above). |
| Major Fraud | Fix | Imposters count as 6 until the next reveal; no dice are rolled for them. |
| Cook the Books | Fix | Pair order inverted until the next reveal (see above). |
| Prime Sabacc | Fix | Roll 2d6 and pick one value `p`; `p` becomes the promoted pair until the next reveal. A later Prime overrides it. |
| Embargo | Trick | The next active player (clockwise) must Stand on their next turn. They may still play one token first. Applies once, then clears. |
| Immunity | Trick | Until the next reveal you cannot be affected by other players' Stock, Tax and Trick tokens. Self-targeted effects and Fix tokens (Markdown, Cook the Books, Major Fraud, Prime Sabacc) still apply. |
| Exhaustion | Trick | Choose any player (yourself allowed): they discard both cards to their discard piles and draw a new hand (one card from each draw pile). |
| Direct Transaction | Trick | Choose another player: swap hands. |

Details:

- Taxed chips are removed from the game (they do not go to the taxer or to any hand pot).
- Embezzled chips count as invested in the thief's hand pot: they are only kept if the
  thief wins the round.
- Targeted tokens cannot target an immune player and are not offered as legal actions
  against them. Target Tariff, Target Audit and Direct Transaction require another player.
  Exhaustion may target yourself even while you are immune.
- Embargo and Immunity are the only token effects that can cross a reveal: Embargo stays
  pending until the target's next turn even if that is in the next round. Everything else
  expires at the reveal.
- If a draw pile empties, its family's discard pile (without the card in hand) is shuffled
  to form a new draw pile.

## Reveal and payout

1. Reveal order starts with the round's starting player and goes clockwise. All hands are
   public during the reveal.
2. Resolve Imposter dice choices in that order (unless Major Fraud is active).
3. Evaluate hands with the effects active at the reveal. All players with the strongest
   hand are winners.
4. Payout, in this order:
   - Winners: each gets their own hand pot back into stock and pays no tax.
   - Losers: lose their hand pot (it is gone from the game).
     - Losing with a pair (including Pure Sabacc): tax 1 chip.
     - Losing without a pair: tax equal to the difference.
     - Tax is deducted from stock, floored at 0. Taxed chips are gone.
5. Any player with 0 chips after the payout is eliminated.

## Game end

- If exactly one player still has chips after the reveal: that player wins the game and the
  credits pot.
- If no player has chips after the reveal: the round's winner(s) win the game.
- Otherwise the host continues to the next round. Eliminated seats are skipped in turn
  order and rotation, are not dealt cards, cannot be targeted and get no more turns. The
  host seat (seat 0) can still press Continue even if its player was eliminated.

## Information visibility

- Before the reveal, a player sees: their own hand and remaining tokens; everyone's chips,
  hand pots, number of tokens left, played tokens, turn counts, Stand and immunity status,
  and whether each is eliminated; the count of each draw pile; the top card and size of
  each discard pile; all round effects, current dice roll, played tokens.
- They never see: opponents' hands, opponents' unplayed tokens, or any card inside a draw
  pile. A card being drawn from a face-down pile is visible only to the drawer until it is
  discarded. A card drawn from a face-up discard pile is public.
- At the reveal all hands, resolved Imposter values and the round summary become public.

## Host, identity, joining (networking layer)

- Online games are direct peer-to-peer over iroh. The host's game engine is authoritative:
  it validates every action and sends each client only its own redacted view.
- Each install has a persistent iroh identity key. The host shares an invite code (the
  host's endpoint id encoded as text); clients paste it to join. The host accepts first-time
  joins; a known identity reconnecting to a running game returns to its seat.
- The host drives bots (they receive the same redacted view as a human). The host can hand
  an abandoned human seat to a bot.
