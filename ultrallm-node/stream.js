/**
 * Streaming helpers for @ultrallm/node
 *
 * Provides an AsyncIterator wrapper for the callback-based streaming API.
 */

const { completionStream, StreamEventType } = require('./index.js');

/**
 * Create an async iterator for streaming completions.
 *
 * @param {import('./index').CompletionOptions} options - Completion options
 * @returns {AsyncGenerator<import('./index').StreamChunk, void, void>} Async iterator yielding stream chunks
 *
 * @example
 * ```javascript
 * const { createStream } = require('@ultrallm/node/stream');
 *
 * // Use as async iterator
 * for await (const chunk of createStream({
 *   model: 'openai/gpt-4',
 *   messages: [{ role: 'user', content: 'Hello!' }]
 * })) {
 *   if (chunk.content) {
 *     process.stdout.write(chunk.content);
 *   }
 * }
 * ```
 */
async function* createStream(options) {
  // Create a queue to hold chunks
  const queue = [];
  let done = false;
  let error = null;
  let resolveNext = null;

  // Start streaming in the background
  const streamPromise = completionStream(options, (event) => {
    if (event.type === StreamEventType.Chunk && event.chunk) {
      queue.push(event.chunk);
      if (resolveNext) {
        resolveNext();
        resolveNext = null;
      }
    } else if (event.type === StreamEventType.Error) {
      error = new Error(event.error || 'Stream error');
      done = true;
      if (resolveNext) {
        resolveNext();
        resolveNext = null;
      }
    } else if (event.type === StreamEventType.Done) {
      done = true;
      if (resolveNext) {
        resolveNext();
        resolveNext = null;
      }
    }
  });

  // Yield chunks as they arrive
  try {
    while (true) {
      // If we have chunks in the queue, yield them
      if (queue.length > 0) {
        yield queue.shift();
        continue;
      }

      // If done and queue is empty, we're finished
      if (done) {
        if (error) {
          throw error;
        }
        return;
      }

      // Wait for more data
      await new Promise((resolve) => {
        resolveNext = resolve;
      });
    }
  } finally {
    // Ensure the stream promise completes
    await streamPromise.catch(() => {});
  }
}

/**
 * Collect all chunks from a stream into a single string.
 *
 * @param {import('./index').CompletionOptions} options - Completion options
 * @returns {Promise<{content: string, finishReason: string|null}>} The complete response content
 *
 * @example
 * ```javascript
 * const { collectStream } = require('@ultrallm/node/stream');
 *
 * const result = await collectStream({
 *   model: 'openai/gpt-4',
 *   messages: [{ role: 'user', content: 'Hello!' }]
 * });
 * console.log(result.content);
 * ```
 */
async function collectStream(options) {
  const chunks = [];
  let finishReason = null;

  for await (const chunk of createStream(options)) {
    if (chunk.content) {
      chunks.push(chunk.content);
    }
    if (chunk.finishReason) {
      finishReason = chunk.finishReason;
    }
  }

  return {
    content: chunks.join(''),
    finishReason,
  };
}

/**
 * Stream with a callback for each chunk (simpler alternative to async iterator).
 *
 * @param {import('./index').CompletionOptions} options - Completion options
 * @param {(chunk: import('./index').StreamChunk) => void} onChunk - Callback for each chunk
 * @returns {Promise<{content: string, finishReason: string|null}>} The complete response when done
 *
 * @example
 * ```javascript
 * const { streamWithCallback } = require('@ultrallm/node/stream');
 *
 * await streamWithCallback(
 *   { model: 'openai/gpt-4', messages: [{ role: 'user', content: 'Hello!' }] },
 *   (chunk) => {
 *     if (chunk.content) process.stdout.write(chunk.content);
 *   }
 * );
 * ```
 */
async function streamWithCallback(options, onChunk) {
  const chunks = [];
  let finishReason = null;

  for await (const chunk of createStream(options)) {
    onChunk(chunk);
    if (chunk.content) {
      chunks.push(chunk.content);
    }
    if (chunk.finishReason) {
      finishReason = chunk.finishReason;
    }
  }

  return {
    content: chunks.join(''),
    finishReason,
  };
}

module.exports = {
  createStream,
  collectStream,
  streamWithCallback,
};
