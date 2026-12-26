// Ported from src/plan.rs @ 04f3071: a small language for payment promises.
// A Plan waits for Witness events. When its condition is met it becomes a plain Payment.
import { cat, eq, i64, u32, date } from "./bincode.js";

export const Timestamp = (dt) => ({ kind: "Timestamp", dt });
export const Signature = (pubkey) => ({ kind: "Signature", pubkey });

export function isSatisfied(cond, witness) {
  if (cond.kind !== witness.kind) return false;
  return cond.kind === "Signature" ? eq(cond.pubkey, witness.pubkey) : cond.dt <= witness.dt;
}

export const newPayment = (tokens, to) => ({ kind: "Pay", payment: { tokens, to } });
export const newAuthorizedPayment = (from, tokens, to) => ({ kind: "After", cond: Signature(from), payment: { tokens, to } });
export const newFuturePayment = (dt, tokens, to) => ({ kind: "After", cond: Timestamp(dt), payment: { tokens, to } });
export const newCancelableFuturePayment = (dt, from, tokens, to) => ({
  kind: "Race",
  a: { cond: Timestamp(dt), payment: { tokens, to } },
  b: { cond: Signature(from), payment: { tokens, to: from } },
});

export const isComplete = (plan) => plan.kind === "Pay";
export const planVerify = (plan, spendable) => plan.kind === "Race"
  ? plan.a.payment.tokens === spendable && plan.b.payment.tokens === spendable
  : plan.payment.tokens === spendable;

// Returns the reduced plan. (2018 changed it in place; the result is the same.)
export function applyWitness(plan, witness) {
  if (plan.kind === "After" && isSatisfied(plan.cond, witness)) return { kind: "Pay", payment: plan.payment };
  if (plan.kind === "Race") for (const side of [plan.a, plan.b]) if (isSatisfied(side.cond, witness)) return { kind: "Pay", payment: side.payment };
  return plan;
}

const condBytes = (c) => c.kind === "Timestamp" ? cat(u32(0), date(c.dt)) : cat(u32(1), c.pubkey);
const payBytes = (p) => cat(i64(p.tokens), p.to);
export const planBytes = (plan) =>
  plan.kind === "Pay" ? cat(u32(0), payBytes(plan.payment))
  : plan.kind === "After" ? cat(u32(1), condBytes(plan.cond), payBytes(plan.payment))
  : cat(u32(2), condBytes(plan.a.cond), payBytes(plan.a.payment), condBytes(plan.b.cond), payBytes(plan.b.payment));
