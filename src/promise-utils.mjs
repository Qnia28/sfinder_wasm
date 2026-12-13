/**
 * Single-flight loader with a retry-safe cache.
 *
 * Wraps a factory so that:
 *
 * 1. concurrent callers share one in-flight promise;
 * 2. a resolved value stays cached until reset;
 * 3. a rejection clears the cache, so the next caller starts a fresh attempt
 *    instead of awaiting a permanently poisoned promise;
 * 4. a stale rejection handler cannot clear a newer attempt: it only clears the
 *    cache while the cache still holds its own promise.
 *
 * Reset detaches an in-flight attempt without cancelling it for existing callers.
 *
 * A synchronous throw from `factory` is turned into a rejection, so it is
 * retryable on the same terms.
 */
export function retryableLoader(factory) {
  let current = null;
  function load() {
    if (current) return current;
    const attempt = Promise.resolve()
      .then(() => factory())
      .catch((error) => {
        if (current === attempt) current = null;
        throw error;
      });
    current = attempt;
    return attempt;
  }
  load.reset = () => { current = null; };
  return load;
}

/**
 * Per-key `retryableLoader`, with the same four invariants held independently
 * for each key. Used for the Worker's solver-per-height cache, where two
 * concurrent requests at the same height must share one construction.
 */
export function keyedRetryableLoader(factory) {
  const loaders = new Map();
  function load(key) {
    let loader = loaders.get(key);
    if (!loader) {
      loader = retryableLoader(() => factory(key));
      loaders.set(key, loader);
    }
    return loader();
  }
  load.clear = () => loaders.clear();
  return load;
}
