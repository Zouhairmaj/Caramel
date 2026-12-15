/** Whether `url` ends with a port (`http://caramel.local:8098`). */
export function hasPort(url: string): boolean {
  return /:\d+$/.test(url);
}

/** `http://caramel.local:8098` → `http://caramel.local`. */
export function withoutPort(url: string): string {
  return url.replace(/:\d+$/, '');
}
