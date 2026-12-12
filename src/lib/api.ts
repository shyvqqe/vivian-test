export class ApiError extends Error {
  status: number;

  constructor(message: string, status: number) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

export async function apiRequest<T>(
  path: string,
  options: RequestInit = {},
  timeoutMs = 12000,
): Promise<T> {
  const controller = new AbortController();
  const timer = window.setTimeout(() => controller.abort(), timeoutMs);

  try {
    const response = await fetch(path, {
      credentials: 'same-origin',
      ...options,
      signal: options.signal ?? controller.signal,
    });

    const contentType = response.headers.get('content-type') ?? '';
    let payload: unknown = null;

    if (contentType.includes('application/json')) {
      try {
        payload = await response.json();
      } catch {
        throw new ApiError('The server returned malformed JSON.', response.status);
      }
    } else {
      const text = await response.text();
      if (!response.ok) {
        throw new ApiError(
          `Request failed with HTTP ${response.status}${text ? '' : ''}.`,
          response.status,
        );
      }
      throw new ApiError('The server returned an unexpected non-JSON response.', response.status);
    }

    if (!response.ok) {
      const msg =
        payload && typeof payload === 'object' && 'error' in payload && typeof (payload as { error: unknown }).error === 'string'
          ? (payload as { error: string }).error
          : `Request failed with HTTP ${response.status}.`;
      throw new ApiError(msg, response.status);
    }

    return payload as T;
  } catch (err) {
    if (err instanceof ApiError) throw err;
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw new ApiError('The request timed out. Please try again.', 408);
    }
    throw new ApiError(
      err instanceof Error ? err.message : 'Unable to reach the server.',
      0,
    );
  } finally {
    window.clearTimeout(timer);
  }
}
