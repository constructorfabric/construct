const key = 'construct.sample-data';

/**
 * Whether the person turned sample data on. Sample text stands in where the agent has no real
 * answer yet; nothing of it shows unless this is on, so a release build shows none by default.
 */
export function sampleDataOn(): boolean {
  try {
    return window.localStorage.getItem(key) === 'on';
  } catch {
    return false;
  }
}
