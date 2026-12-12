# Test-only TLS files for `tests/updates_flow.rs`

The update code only talks to `caramel.video` and GitHub over HTTPS. The test starts a local fake GitHub
behind a local proxy, so it needs a certificate for `github.com` and the other update
hosts (and `caramel.video`, CAR-282) that only the test client trusts:

- `ca.pem`: a throwaway certificate authority, trusted by the test client only (its key
  was deleted right after signing `server.pem`).
- `server.pem` / `server.key`: certificate and key of the fake GitHub, signed by `ca.pem`,
  valid for `github.com`, `api.github.com`, `objects.githubusercontent.com`,
  `release-assets.githubusercontent.com` and `caramel.video` until 2126.

They are not secrets: nothing outside the tests trusts `ca.pem`.

Made with OpenSSL (P-256), CAR-277, made again with `caramel.video` added for CAR-282:

```sh
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout ca.key -out ca.pem \
  -days 36500 -subj "/CN=Caramel test CA (tests only)" \
  -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign"
openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout server.key -out server.csr \
  -subj "/CN=github.com"
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -out server.pem -days 36500 -extfile ext
openssl pkcs8 -topk8 -nocrypt -in server.key -out server.key   # PKCS#8
```

`ext` holds the `subjectAltName` list above (`caramel.video` included), `basicConstraints=CA:FALSE`,
`keyUsage=digitalSignature` and `extendedKeyUsage=serverAuth`.
