/** One operation in flight, one replaceable pending value. Flush also waits for a trailing write. */
export function latestWriter<T>(send: (value: T) => Promise<void>) {
  let next: { value: T } | undefined;
  let pending: Promise<void> | undefined;
  async function drain() {
    try {
      while (next) {
        const { value } = next;
        next = undefined;
        await send(value);
      }
    } finally {
      pending = undefined;
    }
  }
  return {
    put(value: T) {
      next = { value };
      pending ??= drain();
    },
    async flush() {
      while (pending) await pending;
    },
  };
}
