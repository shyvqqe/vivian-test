import { useCallback, useEffect, useState } from 'react';
import { apiRequest, ApiError } from './lib/api';
import { TopBar, type AppView } from './components/TopBar';
import { DashboardView } from './components/DashboardView';
import { MusicView } from './components/MusicView';
import { ProfileView } from './components/ProfileView';
import { GamesView } from './components/GamesView';
import type { SessionResponse } from './types/vivian';

function readInitialRoute(): {
  view: AppView;
  guildId?: string;
  memberId?: string;
  infoQuery?: string;
} {
  const params = new URLSearchParams(window.location.search);
  const pathname = window.location.pathname.toLowerCase();
  if (pathname === '/game' || pathname === '/games') {
    return { view: 'games' };
  }
  if (pathname === '/info') {
    return { view: 'profiles', infoQuery: params.get('q') ?? '@youki' };
  }
  if (pathname === '/card' || pathname === '/cards') {
    return { view: 'profiles' };
  }
  const pathMatch = window.location.pathname.match(
    /^\/profile\/([1-9][0-9]{0,19})\/([1-9][0-9]{0,19})$/,
  );
  if (pathMatch) {
    return { view: 'profiles', guildId: pathMatch[1], memberId: pathMatch[2] };
  }
  const viewParam = params.get('view');
  const guildParam = params.get('guild') ?? undefined;
  const memberParam = params.get('member') ?? params.get('user') ?? undefined;
  if (viewParam === 'music') {
    return { view: 'music', guildId: guildParam };
  }
  if (viewParam === 'games' || viewParam === 'game') {
    return { view: 'games' };
  }
  if (viewParam === 'info') {
    return { view: 'profiles', infoQuery: params.get('q') ?? '@youki' };
  }
  if (viewParam === 'profiles' || viewParam === 'card' || (guildParam && memberParam)) {
    return { view: 'profiles', guildId: guildParam, memberId: memberParam };
  }
  return { view: 'dashboard', guildId: guildParam, memberId: memberParam };
}

export default function App() {
  const initial = readInitialRoute();
  const [activeView, setActiveView] = useState<AppView>(initial.view);
  const [profileTarget, setProfileTarget] = useState<{
    guildId?: string;
    memberId?: string;
    infoQuery?: string;
  }>({
    guildId: initial.guildId,
    memberId: initial.memberId,
    infoQuery: initial.infoQuery,
  });
  const [sessionReady, setSessionReady] = useState<boolean>(false);
  const [authenticated, setAuthenticated] = useState<boolean>(false);
  const [csrf, setCsrf] = useState<string>('');
  const [currentUserId, setCurrentUserId] = useState<string>('');
  const [authBusy, setAuthBusy] = useState<boolean>(false);

  useEffect(() => {
    let active = true;
    apiRequest<SessionResponse>('/api/session')
      .then((session) => {
        if (!active) return;
        setAuthenticated(true);
        setCsrf(session.csrf);
        setCurrentUserId(session.user?.id ?? '');
      })
      .catch((err) => {
        if (!active) return;
        if (err instanceof ApiError && err.status === 401) {
          setAuthenticated(false);
          setCsrf('');
          setCurrentUserId('');
        }
      })
      .finally(() => {
        if (active) setSessionReady(true);
      });
    return () => {
      active = false;
    };
  }, []);

  const handleNavigate = useCallback((view: AppView) => {
    setActiveView(view);
    const url = new URL(window.location.href);
    url.pathname = view === 'games' ? '/game' : '/';
    url.searchParams.set('view', view);
    if (view !== 'profiles') {
      url.searchParams.delete('guild');
      url.searchParams.delete('member');
      url.searchParams.delete('q');
      document.title =
        view === 'music'
          ? 'Vivian — Music Queue'
          : view === 'games'
            ? 'Vivian — /game Arena & Media'
            : 'Vivian — Community Dashboard';
    }
    window.history.replaceState(null, '', url.toString());
  }, []);

  const handleSignOut = async () => {
    setAuthBusy(true);
    try {
      await apiRequest('/auth/logout', {
        method: 'POST',
        headers: { 'X-CSRF-Token': csrf },
      });
      setAuthenticated(false);
      setCsrf('');
      setCurrentUserId('');
      setActiveView('dashboard');
    } catch {
      setAuthenticated(false);
      setCsrf('');
      setCurrentUserId('');
    } finally {
      setAuthBusy(false);
    }
  };

  const handleSignIn = async () => {
    setAuthBusy(true);
    try {
      const result = await apiRequest<{
        authenticated?: boolean;
        csrf?: string;
        user?: { id: string };
        redirectUrl?: string;
      }>('/auth/login', { method: 'POST' });
      if (result.redirectUrl) {
        window.location.assign(result.redirectUrl);
        return;
      }
      if (result.authenticated && result.csrf) {
        setAuthenticated(true);
        setCsrf(result.csrf);
        setCurrentUserId(result.user?.id ?? '');
      }
    } catch {
      window.location.assign('/auth/login');
    } finally {
      setAuthBusy(false);
    }
  };

  const handleOpenPublicProfile = (guildId: string, memberId?: string) => {
    const url = new URL(window.location.href);
    url.pathname = '/';
    url.searchParams.delete('q');
    window.history.replaceState(null, '', url.toString());
    setProfileTarget({
      guildId,
      memberId: memberId || '90128471928371001',
    });
    setActiveView('profiles');
  };

  return (
    <div id="top" className="min-h-screen bg-[var(--bg)] text-[var(--ink)]">
      <TopBar
        activeView={activeView}
        onNavigate={handleNavigate}
        authenticated={authenticated}
        onSignOut={handleSignOut}
        onSignIn={handleSignIn}
        authBusy={authBusy}
      />

      {activeView === 'dashboard' && sessionReady && (
        <DashboardView
          authenticated={authenticated}
          csrf={csrf}
          onAuthChange={(nextAuth, nextCsrf) => {
            setAuthenticated(nextAuth);
            if (nextCsrf !== undefined) setCsrf(nextCsrf);
          }}
          onSignIn={handleSignIn}
          onOpenPublicProfile={handleOpenPublicProfile}
          onOpenProfilesDirectory={() => handleNavigate('profiles')}
        />
      )}

      {activeView === 'music' && sessionReady && (
        <MusicView authenticated={authenticated} csrf={csrf} onSignIn={handleSignIn} />
      )}

      {activeView === 'profiles' && (
        <ProfileView
          initialGuildId={profileTarget.guildId}
          initialMemberId={profileTarget.memberId}
          initialInfoQuery={profileTarget.infoQuery}
          authenticated={authenticated}
          csrf={csrf}
          currentUserId={currentUserId}
        />
      )}

      {activeView === 'games' && (
        <GamesView authenticated={authenticated} csrf={csrf} />
      )}
    </div>
  );
}
