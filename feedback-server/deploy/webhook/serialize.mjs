// Runs `run(done)` one at a time. Triggers that arrive during a run become one follow-up run.
export function createSerialRunner(run, onCoalesce) {
  let running = false
  let queued = false

  function start() {
    running = true
    let settled = false

    run(() => {
      if (settled) return
      settled = true
      running = false

      if (queued) {
        queued = false
        start()
      }
    })
  }

  return function trigger() {
    if (running) {
      if (!queued) onCoalesce?.()
      queued = true
      return
    }
    start()
  }
}
