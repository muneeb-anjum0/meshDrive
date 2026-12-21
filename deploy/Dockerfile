FROM scratch
ENV LD_LIBRARY_PATH=/lib64:/lib/x86_64-linux-gnu
COPY root/ /
ENTRYPOINT ["/daemon","/data/config.toml"]
