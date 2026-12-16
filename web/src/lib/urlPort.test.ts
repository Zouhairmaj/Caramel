import { describe, expect, it } from 'vitest';
import { hasPort, withoutPort } from './urlPort';

describe('urlPort', () => {
  it('sees the port only when the address has one', () => {
    expect(hasPort('http://caramel.local:8098')).toBe(true);
    expect(hasPort('http://caramel.local')).toBe(false);
  });

  it('drops the port', () => {
    expect(withoutPort('http://caramel-2.local:8096')).toBe('http://caramel-2.local');
    expect(withoutPort('http://caramel.local')).toBe('http://caramel.local');
  });
});
