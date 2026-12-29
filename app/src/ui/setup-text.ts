import { setupDays } from '../dashboard-setup-protocol';
import type { SetupEstimate, SetupPayer, SetupRange, SetupUsed } from '../dashboard-setup-protocol';
import { dollars, roughCount } from '../first-read-cost-text';
import { t } from '../translation';

const kilobyte = 1024;
const megabyte = kilobyte * 1024;

/** A size as the page shows it: `812 B`, `12.5 KB`, `3.2 MB`. */
export function formatSize(bytes: number): string {
  if (bytes < kilobyte) {
    return t('Size.Bytes', { size: Math.round(bytes) });
  }
  if (bytes < megabyte) {
    return t('Size.Kilobytes', { size: (bytes / kilobyte).toFixed(1) });
  }
  return t('Size.Megabytes', { size: (bytes / megabyte).toFixed(1) });
}

/** From here on a time is told in hours. */
const longMinutes = 120;

const minutesText = (minutes: number): string =>
  minutes === 1 ? t('SetupCost.Minute') : t('SetupCost.Minutes', { minutes });
const hoursText = (hours: number): string =>
  hours === 1 ? t('SetupCost.Hour') : t('SetupCost.Hours', { hours });

/** A range of minutes, wider rather than narrower: by five minutes from 20 on, then by the hour. */
function timeRange({ low, high }: SetupRange): string {
  const step = (minutes: number): number => (minutes < 20 ? 1 : 5);
  const least = Math.floor(low / step(low)) * step(low);
  const most = Math.ceil(high / step(high)) * step(high);
  if (most < longMinutes) {
    return t('SetupCost.Range', { low: least, high: minutesText(most) });
  }
  return t('SetupCost.Range', {
    low: least < longMinutes ? minutesText(least) : Math.floor(least / 60),
    high: hoursText(Math.ceil(most / 60)),
  });
}

/** "Claude Team plan", or "Claude plan" when its name is not known. */
const planText = ({ name }: Extract<SetupPayer, { kind: 'plan' }>): string =>
  name === undefined ? t('SetupCost.SomePlan') : t('SetupCost.NamedPlan', { name });

/** What the run uses and who pays for it. */
function payText({
  payer,
  usd,
  ...estimate
}: Extract<SetupEstimate, { state: 'ready' }>): string {
  const { low, high } = estimate.tokens;
  const tokens = t('SetupCost.Range', { low: roughCount(low), high: roughCount(high) });
  if (payer.kind === 'plan') {
    return t('SetupCost.Plan', { tokens, plan: planText(payer) });
  }
  if (payer.kind === 'model' || usd === null) {
    return t('SetupCost.Model', { tokens });
  }
  return t(payer.kind === 'key' ? 'SetupCost.Key' : 'SetupCost.Account', {
    tokens,
    dollars: t('SetupCost.Range', { low: `$${usd.low}`, high: `$${usd.high}` }),
  });
}

/** What is said of a setup before it starts, once the agent has counted: a line for each thing. */
export function estimateTexts(estimate: SetupEstimate): readonly string[] {
  if (estimate.state !== 'ready') {
    return estimate.state === 'empty'
      ? [t('SetupCost.Empty', { days: setupDays })]
      : [t('SetupCost.Unknown')];
  }
  const { sessions, minutes } = estimate;
  const what =
    sessions === 0
      ? t('SetupCost.NothingNew')
      : t(sessions === 1 ? 'SetupCost.ReadsOne' : 'SetupCost.Reads', { sessions, days: setupDays });
  return [`${what} ${t('SetupCost.Time', { time: timeRange(minutes) })}`, payText(estimate)];
}

function durationText(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  if (minutes === 0) {
    return t('SetupCost.UnderMinute');
  }
  if (minutes < 60) {
    return minutesText(minutes);
  }
  const hours = hoursText(Math.floor(minutes / 60));
  return minutes % 60 === 0 ? hours : `${hours} ${minutesText(minutes % 60)}`;
}

function usedWhat({ payer, usd, ...used }: SetupUsed): string {
  const time = durationText(used.seconds);
  const tokens = roughCount(used.tokens);
  if (used.calls === 0) {
    return time;
  }
  if (payer.kind === 'plan') {
    return t('SetupCost.UsedPlan', { time, tokens, plan: planText(payer) });
  }
  if (payer.kind === 'model' || usd === null) {
    return t('SetupCost.UsedModel', { time, tokens });
  }
  const price = dollars(usd);
  return payer.kind === 'key'
    ? t('SetupCost.UsedKey', { time, price })
    : t('SetupCost.UsedAccount', { time, tokens, price });
}

/** What a run has used `soFar`, or used in all. */
export function usedText(used: SetupUsed, soFar: boolean): string {
  return t(soFar ? 'SetupCost.SoFar' : 'SetupCost.InAll', { what: usedWhat(used) });
}
