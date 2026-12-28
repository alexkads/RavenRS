# The package of Raven Pennyworth. Made by pacote/gerar-rpm.sh, which builds the release binaries and
# the panel for the browser first and passes the version; it is not meant to run by hand.

Name:           rpw
Version:        %{versao}
Release:        %{lancamento}%{?dist}
Summary:        A CI/CD server of its own, made of plugins, in a fraction of the memory of Jenkins
License:        MIT OR Apache-2.0
URL:            https://github.com/alexkads/RavenRS/tree/master/tools/raven-pennyworth
Source0:        rpw
Source1:        rpw-agent
Source2:        rpw.service
Source3:        rpw.sysusers
Source4:        painel.tar
Source5:        README.md
Source6:        agentes-de-outro-usuario.conf
Source7:        rpw-explicador
Source8:        rpw-explicador.socket
Source9:        rpw-explicador@.service
ExclusiveArch:  x86_64

BuildRequires:  systemd-rpm-macros
Requires:       systemd
Requires:       git
%{?systemd_requires}
%{?sysusers_requires_compat}
# Raven CI was the name before 0.1.10 (#1140): this package takes its place on an upgrade.
Obsoletes:      raven-ci < 0.1.10
Provides:       raven-ci = %{version}-%{release}

%description
Raven Pennyworth is a CI/CD server whose core holds only the queue, the model of jobs and builds and the
register of plugins: the pipeline formats (.rpw.toml and the declarative Jenkinsfile), the
steps (sh, cargo, docker, kubernetes), git, GitHub and Azure DevOps, the triggers, the
credentials, the publishers, the notices and the agents are all plugins. It comes with the panel
for the browser at /painel/ and the agent rpw-agent.

The service rpw runs as the user rpw, with its data in /var/lib/rpw, listening on
127.0.0.1:8090, with MemoryMax=256M. A new server has nobody: its log, and
`rpw --dados /var/lib/rpw servico estado --sistema`, say the address of the panel and the code that
makes the first administrator there.

%package explicador
Summary:        Explains why a build of Raven Pennyworth failed, with a model of AI that runs on the machine
Obsoletes:      raven-ci-explicador < 0.1.10
Provides:       raven-ci-explicador = %{version}-%{release}
Requires:       %{name} = %{version}-%{release}

%description explicador
rpw-explicador and its socket of systemd: the plugin explain of Raven Pennyworth asks it why a build
failed, and a model of ravenrs-ai (qwen3-1.7b-q4 unless said) answers in two or three sentences.
Each request runs in an instance of its own, with MemoryMax=6G and no network, out of the
server's process. Download the model once, with network:

  sudo -u rpw rpw-explicador baixar --pasta /var/lib/rpw-explicador/modelos

then switch the plugin on: rpw plugins ligar explain.

%prep
# Nothing to prepare: the binaries and the panel come built.

%build
# Idem.

%install
install -Dpm 0755 %{SOURCE0} %{buildroot}%{_bindir}/rpw
install -Dpm 0755 %{SOURCE1} %{buildroot}%{_bindir}/rpw-agent
install -Dpm 0644 %{SOURCE2} %{buildroot}%{_unitdir}/rpw.service
install -Dpm 0644 %{SOURCE3} %{buildroot}%{_sysusersdir}/rpw.conf
install -dm 0755 %{buildroot}%{_datadir}/rpw/painel
tar -xf %{SOURCE4} -C %{buildroot}%{_datadir}/rpw/painel
install -dm 0750 %{buildroot}%{_sharedstatedir}/rpw
install -Dpm 0644 %{SOURCE5} %{buildroot}%{_docdir}/%{name}/README.md
install -Dpm 0644 %{SOURCE6} %{buildroot}%{_datadir}/rpw/agentes-de-outro-usuario.conf
install -Dpm 0755 %{SOURCE7} %{buildroot}%{_bindir}/rpw-explicador
install -Dpm 0644 %{SOURCE8} %{buildroot}%{_unitdir}/rpw-explicador.socket
install -Dpm 0644 %{SOURCE9} %{buildroot}%{_unitdir}/rpw-explicador@.service
install -dm 0750 %{buildroot}%{_sharedstatedir}/rpw-explicador

%pre
%sysusers_create_compat %{SOURCE3}
# On an upgrade (#1153), the server running drains before the package changes: no build starts,
# and the ones running end, so the restart of %postun never kills one in the middle. The rpw on
# the disk is still the old one: one that does not know `drenar` is not waited for.
# RPW_ATUALIZAR_SEM_DRENAR=1 skips it in an emergency.
if [ $1 -ge 2 ] && [ -z "${RPW_ATUALIZAR_SEM_DRENAR:-}" ] && [ -x %{_bindir}/rpw ] \
    && grep -aq 'drenar --local' %{_bindir}/rpw; then
    if ! %{_bindir}/rpw --dados %{_sharedstatedir}/rpw drenar --local --prazo "${RPW_PRAZO_DRENAR:-30m}"; then
        echo "rpw: a drenagem não terminou no prazo; os builds seguem rodando e o servidor continua drenando." >&2
        echo "rpw: espere e tente de novo, ou RPW_ATUALIZAR_SEM_DRENAR=1 para atualizar mesmo assim." >&2
        exit 1
    fi
fi
# From Raven CI (#1140): its data and models move to the new folders, owned by the new user,
# with its service stopped first. The core renames raven-ci.sqlite to rpw.sqlite when it opens.
if [ -d /var/lib/raven-ci ] && [ ! -e /var/lib/rpw ]; then
    systemctl stop raven-ci.service raven-ci-explicador.socket >/dev/null 2>&1 || :
    mv /var/lib/raven-ci /var/lib/rpw
    chown -R rpw:rpw /var/lib/rpw
fi
if [ -d /var/lib/raven-ci-explicador ] && [ ! -e /var/lib/rpw-explicador ]; then
    mv /var/lib/raven-ci-explicador /var/lib/rpw-explicador
    chown -R rpw:rpw /var/lib/rpw-explicador
fi

%post
%systemd_post rpw.service
if [ $1 -eq 1 ]; then
    systemctl enable --now rpw.service >/dev/null 2>&1 || :
fi

%preun
%systemd_preun rpw.service

%postun
# On an upgrade, it starts again with the new binary; the data stays.
%systemd_postun_with_restart rpw.service

%files
%{_bindir}/rpw
%{_bindir}/rpw-agent
%{_unitdir}/rpw.service
%{_sysusersdir}/rpw.conf
%{_datadir}/rpw/painel
%{_datadir}/rpw/agentes-de-outro-usuario.conf
%attr(0750,rpw,rpw) %dir %{_sharedstatedir}/rpw
%doc %{_docdir}/%{name}/README.md

%post explicador
%systemd_post rpw-explicador.socket
if [ $1 -eq 1 ]; then
    systemctl enable --now rpw-explicador.socket >/dev/null 2>&1 || :
fi

%preun explicador
%systemd_preun rpw-explicador.socket

%postun explicador
%systemd_postun_with_restart rpw-explicador.socket

%files explicador
%{_bindir}/rpw-explicador
%{_unitdir}/rpw-explicador.socket
%{_unitdir}/rpw-explicador@.service
%attr(0750,rpw,rpw) %dir %{_sharedstatedir}/rpw-explicador

%changelog
* Mon Dec 28 2026 Alex <alexkads@users.noreply.github.com> - 0.1.37-1
- The priority of a build holds while builds run: the urgent one goes in beside the long one, which gives it the CPU

* Thu Dec 24 2026 Alex <alexkads@users.noreply.github.com> - 0.1.36-1
- The stage and the step that run show as running from when they start

* Tue Dec 22 2026 Alex <alexkads@users.noreply.github.com> - 0.1.35-1
- Applying a configuration reads every pipeline first, and one with an error changes no job

* Tue Dec 22 2026 Alex <alexkads@users.noreply.github.com> - 0.1.34-1
- The keys of programs of a user can be listed and revoked one by one, in the terminal and in the panel

* Fri Dec 18 2026 Alex <alexkads@users.noreply.github.com> - 0.1.33-1
- The desktop panel shows the version the server runs now, also after a restart it did not follow

* Thu Dec 17 2026 Alex <alexkads@users.noreply.github.com> - 0.1.32-1
- A build whose answer was lost on the way goes back to the queue, and cancelling one no agent runs ends it at once

* Thu Dec 17 2026 Alex <alexkads@users.noreply.github.com> - 0.1.31-1
- A second port for the local network, beside the one a proxy uses

* Thu Dec 17 2026 Alex <alexkads@users.noreply.github.com> - 0.1.30-1
- The memory of a control group leaves out the cache of files the kernel gives back

* Thu Dec 17 2026 Alex <alexkads@users.noreply.github.com> - 0.1.29-1
- Every session of AI sees every server, and is told when a build breaks

* Sun Dec 13 2026 Alex <alexkads@users.noreply.github.com> - 0.1.28-1
- Nothing of a build outlives it, not even what detached from its step

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.27-1
- The builds that fit on a machine run together, and so do the branches of a parallel

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.26-1
- A build keeps what its steps measured, and its summary shows it

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.25-1
- The first administrator is made from the panel, with the code in the log of the server
- People stay signed in on their devices, and each device can be signed out

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.24-1
- The server says when a new version is out and updates itself through its queue

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.23-1
- A machine can be paused, switched off or put in maintenance, and a pause can repeat

* Thu Dec 03 2026 Alex <alexkads@users.noreply.github.com> - 0.1.22-1
- A build that waits goes to the machine where it ends first, and says why

* Wed Dec 02 2026 Alex <alexkads@users.noreply.github.com> - 0.1.21-1
- A build goes to the machine that is idle, and one command shows the whole fleet

* Wed Dec 02 2026 Alex <alexkads@users.noreply.github.com> - 0.1.20-1
- An azure-pipelines.yml runs as it is, without publishing, or becomes a .rpw.toml

* Tue Dec 01 2026 Alex <alexkads@users.noreply.github.com> - 0.1.19-1
- A review of the panel: grids fill the window and the noise is gone

* Tue Dec 01 2026 Alex <alexkads@users.noreply.github.com> - 0.1.18-1
- The build, pipeline and queue pages are panels in a DockArea, and each keeps its arrangement

* Tue Dec 01 2026 Alex <alexkads@users.noreply.github.com> - 0.1.17-1
- The browser panel builds again, and the pull request check builds it for wasm32

* Mon Nov 30 2026 Alex <alexkads@users.noreply.github.com> - 0.1.16-1
- Each job says what it is for and each build says why it was asked

* Mon Nov 30 2026 Alex <alexkads@users.noreply.github.com> - 0.1.15-1
- Each running step shows what it does, and its CPU and memory stay with the build

* Sun Nov 29 2026 Alex <alexkads@users.noreply.github.com> - 0.1.14-1
- The panel opened as an app signs in with the key this computer keeps

* Sun Nov 29 2026 Alex <alexkads@users.noreply.github.com> - 0.1.13-1
- The panel stays beside the clock: the queue of tasks on its icon, the menu and the system's notices

* Sun Nov 29 2026 Alex <alexkads@users.noreply.github.com> - 0.1.12-1
- The upgrade drains the server first, so a build running is never killed (#1153)
- What a server that died left of a step is stopped before the build resumes (#1172)

* Sun Nov 29 2026 Alex <alexkads@users.noreply.github.com> - 0.1.11-1
- The vault opens the records the Raven CI sealed again

* Sun Nov 29 2026 Alex <alexkads@users.noreply.github.com> - 0.1.10-1
- Raven CI is now Raven Pennyworth (rpw): it obsoletes raven-ci and moves /var/lib/raven-ci to /var/lib/rpw

* Mon Nov 23 2026 Alex <alexkads@users.noreply.github.com> - 0.1.7-1
- The subpackage rpw-explicador, with its socket of systemd, for the plugin explain

* Mon Nov 23 2026 Alex <alexkads@users.noreply.github.com> - 0.1.6-1
- rpw mcp, the summary of a build and the schema of the pipeline, for sessions of AI

* Mon Nov 23 2026 Alex <alexkads@users.noreply.github.com> - 0.1.5-1
- CPUWeight and IOWeight in place of Nice=10; the drop-in agentes-de-outro-usuario.conf

* Sun Nov 22 2026 Alex <alexkads@users.noreply.github.com> - 0.1.3-1
- First package: the server as a service, the agent and the panel for the browser
