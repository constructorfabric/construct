/**
 * Decides which answers of the agent a page may still show. Reads go out every few seconds and
 * after each Dismiss, and answers do not come back in the order they left; and the agent may stop
 * or come back while one is out. An answer is shown unless the reach of the agent changed since it
 * went out, or an answer of a read that went out later has already been shown.
 */
export interface ReadOrder {
  /** The agent stopped, came back or could not be told: every read that is out is out of date. */
  readonly reachChanged: () => void;
  /** A read goes out. `shows()` is asked when its answer comes. */
  readonly begin: () => Read;
}

export interface Read {
  /** Whether the reach of the agent is still the one this read went out under. */
  readonly sameReach: () => boolean;
  /** Whether this answer may be shown; asking marks it as shown, so call it once, when it is. */
  readonly shows: () => boolean;
}

export function createReadOrder(): ReadOrder {
  let reach = 0;
  let sent = 0;
  let shown = 0;
  return {
    reachChanged: () => {
      reach += 1;
    },
    begin: () => {
      const under = reach;
      sent += 1;
      const mine = sent;
      return {
        sameReach: () => reach === under,
        shows: () => {
          if (reach !== under || mine < shown) {
            return false;
          }
          shown = mine;
          return true;
        },
      };
    },
  };
}
