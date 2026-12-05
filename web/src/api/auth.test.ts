import { describe, expect, it } from 'vitest';
import { isPublicPath, needsSignIn, sanitizeRedirect } from './auth';
import type { SessionUser } from './types';

const USER: SessionUser = {
  id: '6f1c',
  username: 'zouhair',
  display_name: 'zouhair',
  role: 'admin',
  created_at: '2026-12-01T00:00:00Z',
  updated_at: '2026-12-01T00:00:00Z',
};

const READY = { apiConnected: true, onboardingCompleted: true };

describe('isPublicPath', () => {
  it('treats login and onboarding as public', () => {
    expect(isPublicPath('/login')).toBe(true);
    expect(isPublicPath('/onboarding')).toBe(true);
    expect(isPublicPath('/')).toBe(false);
    expect(isPublicPath('/settings')).toBe(false);
    expect(isPublicPath('/loginx')).toBe(false);
  });
});

describe('sanitizeRedirect', () => {
  it('keeps same-origin paths with their search and hash', () => {
    expect(sanitizeRedirect('/settings')).toBe('/settings');
    expect(sanitizeRedirect('/play/42?audio=fr#t')).toBe('/play/42?audio=fr#t');
  });

  it('falls back to home for anything off-origin or malformed', () => {
    expect(sanitizeRedirect(undefined)).toBe('/');
    expect(sanitizeRedirect('')).toBe('/');
    expect(sanitizeRedirect('https://evil.example/')).toBe('/');
    expect(sanitizeRedirect('//evil.example/')).toBe('/');
    expect(sanitizeRedirect('/\\evil.example')).toBe('/');
    expect(sanitizeRedirect('javascript:alert(1)')).toBe('/');
  });

  it('never redirects back to a public page', () => {
    expect(sanitizeRedirect('/login?redirect=/settings')).toBe('/');
    expect(sanitizeRedirect('/onboarding')).toBe('/');
  });

  it('normalizes the path before checking it', () => {
    expect(sanitizeRedirect('/settings/../onboarding')).toBe('/');
    expect(sanitizeRedirect('/movies/%2e%2e/login')).toBe('/');
    expect(sanitizeRedirect('/\t/evil.example')).toBe('/');
    expect(sanitizeRedirect('/media/./42')).toBe('/media/42');
    expect(sanitizeRedirect('/.//evil.example')).toBe('/');
    expect(sanitizeRedirect('/x/..//evil.example/path')).toBe('/');
  });
});

describe('needsSignIn', () => {
  it('redirects a signed-out browser once onboarding is done', () => {
    expect(needsSignIn('/', READY, null)).toBe(true);
    expect(needsSignIn('/settings', READY, null)).toBe(true);
  });

  it('lets signed-in users through', () => {
    expect(needsSignIn('/settings', READY, USER)).toBe(false);
  });

  it('never redirects before onboarding, in offline preview, or on public pages', () => {
    expect(needsSignIn('/', { apiConnected: true, onboardingCompleted: false }, null)).toBe(false);
    expect(needsSignIn('/', { apiConnected: false, onboardingCompleted: true }, null)).toBe(false);
    expect(needsSignIn('/', undefined, null)).toBe(false);
    expect(needsSignIn('/login', READY, null)).toBe(false);
  });
});
