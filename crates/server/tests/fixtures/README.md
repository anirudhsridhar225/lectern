Test-only keys for the mock OpenID provider in `tests/oidc.rs`. Not secret, never used outside tests.
- `oidc_rsa.pem` / `oidc_jwks.json`: RS256 key the mock signs ID tokens with, and its JWKS.
- `apple_key.p8` / `apple_key_pub.pem`: P-256 key standing in for an Apple `.p8` key.
