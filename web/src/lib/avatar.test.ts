import { describe, expect, it } from 'vitest';
import { avatarColor } from './avatar';

describe('avatarColor', () => {
  it('gives an account the same colour whatever the case', () => {
    expect(avatarColor('Zouhair')).toBe(avatarColor('zouhair'));
  });

  // Same examples as `matches_the_web_app` in crates/caramel-server/src/avatar.rs.
  it('matches the server', () => {
    expect(['zouhair', 'sara', 'mehdi', 'admin', 'a', '', '\uFEFFsara', 'Zoé'].map(avatarColor)).toEqual([
      '#2E8540',
      '#C44B0E',
      '#5B6B7F',
      '#C2367A',
      '#C2367A',
      '#2E8540',
      '#2E8540',
      '#6E56CF',
    ]);
  });
});
