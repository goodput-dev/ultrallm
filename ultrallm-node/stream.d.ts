/**
 * Streaming helpers for @ultrallm/node
 */

import { CompletionOptions, StreamChunk } from './index';

/**
 * Result from collecting a stream
 */
export interface StreamResult {
  /** The complete content from all chunks */
  content: string;
  /** The finish reason from the final chunk */
  finishReason: string | null;
}

/**
 * Create an async iterator for streaming completions.
 *
 * @param options - Completion options
 * @returns Async iterator yielding stream chunks
 *
 * @example
 * ```typescript
 * import { createStream } from '@ultrallm/node/stream';
 *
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
export function createStream(options: CompletionOptions): AsyncGenerator<StreamChunk, void, void>;

/**
 * Collect all chunks from a stream into a single string.
 *
 * @param options - Completion options
 * @returns The complete response content and finish reason
 *
 * @example
 * ```typescript
 * import { collectStream } from '@ultrallm/node/stream';
 *
 * const result = await collectStream({
 *   model: 'openai/gpt-4',
 *   messages: [{ role: 'user', content: 'Hello!' }]
 * });
 * console.log(result.content);
 * ```
 */
export function collectStream(options: CompletionOptions): Promise<StreamResult>;

/**
 * Stream with a callback for each chunk.
 *
 * @param options - Completion options
 * @param onChunk - Callback for each chunk
 * @returns The complete response when done
 *
 * @example
 * ```typescript
 * import { streamWithCallback } from '@ultrallm/node/stream';
 *
 * await streamWithCallback(
 *   { model: 'openai/gpt-4', messages: [{ role: 'user', content: 'Hello!' }] },
 *   (chunk) => {
 *     if (chunk.content) process.stdout.write(chunk.content);
 *   }
 * );
 * ```
 */
export function streamWithCallback(
  options: CompletionOptions,
  onChunk: (chunk: StreamChunk) => void
): Promise<StreamResult>;
