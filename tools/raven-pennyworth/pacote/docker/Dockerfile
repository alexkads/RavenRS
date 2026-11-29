# Raven Pennyworth installed from its RPM in a clean Fedora: a controlled place to try a package before
# a machine gets it. The RPM is the one pacote/gerar-rpm.sh made, put beside this file:
#
#   cp ../rpm/rpw-*.rpm . && docker compose up -d --build
#
# A container has no systemd, so the service of the package is not started here: the container
# runs the same command the unit runs, as the same user, with the same data folder.
FROM registry.fedoraproject.org/fedora:45

COPY rpw-*.rpm /tmp/
RUN dnf -y install /tmp/rpw-*.rpm && dnf clean all && rm -f /tmp/rpw-*.rpm \
 && rpw --versao

USER rpw
WORKDIR /var/lib/rpw
VOLUME /var/lib/rpw
EXPOSE 8090
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s \
  CMD curl -fsS http://127.0.0.1:8090/health || exit 1
ENTRYPOINT ["rpw", "--dados", "/var/lib/rpw"]
CMD ["servir", "--endereco", "0.0.0.0:8090", "--executores", "1", "--painel", "/usr/share/rpw/painel"]
