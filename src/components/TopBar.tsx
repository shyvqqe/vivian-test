import React from 'react';
import { LogIn, LogOut } from 'lucide-react';

export type AppView = 'dashboard' | 'music' | 'profiles';

interface TopBarProps {
  activeView: AppView;
  onNavigate: (view: AppView) => void;
  authenticated: boolean;
  onSignOut: () => void;
  onSignIn: () => void;
  authBusy: boolean;
}

export const TopBar: React.FC<TopBarProps> = ({
  activeView,
  onNavigate,
  authenticated,
  onSignOut,
  onSignIn,
  authBusy,
}) => {
  return (
    <header className="sticky top-0 z-30 border-b border-[var(--line)] bg-[#0e0d0c]/90 backdrop-blur-md">
      <div className="mx-auto flex h-16 max-w-[1200px] items-center justify-between gap-2 px-4 sm:gap-8 sm:px-7">
        {/* Zone 1: Single-line brand wordmark */}
        <a
          href="#top"
          onClick={(e) => {
            e.preventDefault();
            onNavigate('dashboard');
          }}
          className="font-display shrink-0 whitespace-nowrap text-xl font-medium tracking-tight text-[var(--ink)] no-underline sm:text-2xl"
        >
          vivian<span className="text-[var(--accent)]">.</span>
        </a>

        {/* Zone 2: Clean single-line text nav links */}
        <nav aria-label="Primary navigation" className="flex items-center gap-3.5 sm:gap-8">
          <a
            href="#dashboard"
            onClick={(e) => {
              e.preventDefault();
              onNavigate('dashboard');
            }}
            aria-current={activeView === 'dashboard' ? 'page' : undefined}
            className={`whitespace-nowrap shrink-0 border-b-2 py-1 text-xs font-medium transition-colors sm:text-sm ${
              activeView === 'dashboard'
                ? 'border-[var(--accent)] text-[var(--ink)]'
                : 'border-transparent text-[var(--muted)] hover:text-[var(--ink)]'
            }`}
          >
            Dashboard
          </a>
          <a
            href="#music"
            onClick={(e) => {
              e.preventDefault();
              onNavigate('music');
            }}
            aria-current={activeView === 'music' ? 'page' : undefined}
            className={`whitespace-nowrap shrink-0 border-b-2 py-1 text-xs font-medium transition-colors sm:text-sm ${
              activeView === 'music'
                ? 'border-[var(--accent)] text-[var(--ink)]'
                : 'border-transparent text-[var(--muted)] hover:text-[var(--ink)]'
            }`}
          >
            Music
          </a>
          <a
            href="#profiles"
            onClick={(e) => {
              e.preventDefault();
              onNavigate('profiles');
            }}
            aria-current={activeView === 'profiles' ? 'page' : undefined}
            className={`whitespace-nowrap shrink-0 border-b-2 py-1 text-xs font-medium transition-colors sm:text-sm ${
              activeView === 'profiles'
                ? 'border-[var(--accent)] text-[var(--ink)]'
                : 'border-transparent text-[var(--muted)] hover:text-[var(--ink)]'
            }`}
          >
            Profiles
          </a>
        </nav>

        {/* Zone 3: Single primary action */}
        <div className="flex shrink-0 items-center">
          {authenticated ? (
            <button
              type="button"
              onClick={onSignOut}
              disabled={authBusy}
              className="inline-flex min-h-9 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg border border-[var(--line-strong)] bg-[#211c23] px-2.5 py-1.5 text-xs font-medium text-[var(--ink)] transition-colors hover:border-[var(--accent)] hover:bg-[#2a232d] disabled:cursor-wait disabled:opacity-50 sm:min-h-10 sm:gap-2 sm:px-4 sm:py-2"
            >
              <LogOut className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
              <span>Sign out</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={onSignIn}
              disabled={authBusy}
              className="inline-flex min-h-9 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-lg bg-[var(--accent)] px-2.5 py-1.5 text-xs font-semibold text-[var(--accent-ink)] transition-colors hover:bg-[var(--accent-hover)] disabled:cursor-wait disabled:opacity-50 sm:min-h-10 sm:gap-2 sm:px-4 sm:py-2"
            >
              <LogIn className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Sign in</span>
            </button>
          )}
        </div>
      </div>
    </header>
  );
};
