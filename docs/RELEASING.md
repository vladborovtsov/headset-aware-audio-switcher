# Releasing

Releases are built and published by `.github/workflows/ci.yml` when a tag starting with `v` is
pushed. The in-app updater (`headset-aware-audio-switcher update`) only installs releases that
this process produced and signed.

## One-time setup: the signing key

Releases are signed with an Ed25519 key. The **public** half is compiled into the program
(`PUBLIC_KEY_HEX` in `src/update.rs`); the **private** half lives only in the repository secret
`UPDATE_SIGNING_KEY`.

1. Generate a key (done once; the first one already exists):

   ```bash
   openssl genpkey -algorithm ed25519 -out update-signing-key.pem
   openssl pkey -in update-signing-key.pem -pubout -outform DER | tail -c 32 | od -An -tx1 -v | tr -d ' \n'
   ```

   The second command prints the 64-character public key to put in `PUBLIC_KEY_HEX`.
2. On GitHub: *Settings → Secrets and variables → Actions → New repository secret*, name
   `UPDATE_SIGNING_KEY`, value = the whole contents of the `.pem` file.
3. Keep a backup of the `.pem` somewhere safe (a password manager), then delete stray copies.
   Never commit it.

The release job refuses to publish if the secret is missing or does not match
`PUBLIC_KEY_HEX`, so a release that installed copies would reject cannot go out by accident.

### If the key is lost or leaked

* **Lost:** existing installs can still run, but cannot auto-update to releases signed with a new
  key. Generate a new key, change `PUBLIC_KEY_HEX`, publish, and tell users to download that
  release manually once.
* **Leaked:** treat as above, and revoke by publishing a release with a new key promptly. Anyone
  holding the old key can sign archives that existing installs will accept.

## Making a release

1. Change `version` in `Cargo.toml` (and let `Cargo.lock` update), commit and push to `master`.
2. Wait for CI on that commit to pass.
3. Tag and push:

   ```bash
   git tag v0.2.0
   git push origin v0.2.0
   ```

The release job then:

1. fails unless the tag equals `v` + the `Cargo.toml` version,
2. builds both exes (`headset-aware-audio-switcher.exe` and `headset-aware-audio-switcher-gui.exe`), fails unless the CLI's `--version` prints that version, and checks that the GUI starts,
3. zips both exes with `LICENSE`, `THIRD-PARTY-LICENSES.md` and `README.md` as
   `headset-aware-audio-switcher-vX.Y.Z-windows-x64.zip`, with a `.sha256` file,
4. signs the zip (`.sig`, 128 hex characters) with `UPDATE_SIGNING_KEY`,
5. publishes a GitHub Release with the zip, `.sha256` and `.sig` and generated notes.

The updater needs all three assets, so do not delete any of them from a release.

## After changing dependencies

```bash
python3 scripts/gen-third-party.py
```

regenerates `THIRD-PARTY-LICENSES.md` from `cargo metadata`.
