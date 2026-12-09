# The APT signing key

How the key that signs brasa's APT repository is kept, renewed and replaced. The maintainer runs every `gpg`
command here in their own terminal: nobody else (and no tool or assistant) sees the private keys or the passphrase.

## What there is

- **Primary key** (certify only, never expires): kept offline, in a backup. It names the key users trust.
- **Signing subkey** (expires; the release warns 90 days before): the only secret the release workflow holds,
  as `APT_SIGNING_KEY` (base64 of `gpg --export-secret-subkeys`, no passphrase) with its fingerprint in the
  variable `APT_SIGNING_KEY_ID`, both in the `apt-release` environment.
- **Public key** the users hold: `packaging/apt/brasa-archive-keyring.gpg`. The `.deb` installs it in
  `/usr/share/keyrings`, the repository publishes it next to `brasa.sources`, and the README tells people to
  check its fingerprint. See what it holds and when the subkey ends:
  `gpg --show-keys --with-colons packaging/apt/brasa-archive-keyring.gpg` (the expiry is the 7th field of `sub`).

## Why this needs care

The key a user holds stops verifying the repository **the day the subkey expires**, and the only way a user gets
a renewed key is a release (the package ships it) or downloading it again by hand. So the renewed keyring has to
be released **before** the old subkey ends, with time for people to upgrade. The release stops if the subkey has
expired and warns when less than 90 days are left (`APT_KEY_WARN_DAYS`).

## Renew the subkey (extend its date)

1. Restore the primary key from the offline backup into a temporary `GNUPGHOME` (a new folder, mode 700).
2. `gpg --quick-set-expire PRIMARY_FINGERPRINT 2y SUBKEY_FINGERPRINT`.
3. Export the public key over `packaging/apt/brasa-archive-keyring.gpg` (`gpg --export PRIMARY_FINGERPRINT`).
4. Export the secret subkey (`gpg --export-secret-subkeys PRIMARY_FINGERPRINT`), remove its passphrase, base64 it
   and replace the secret `APT_SIGNING_KEY`. The fingerprint does not change.
5. Open a PR with the new keyring and release. Everyone who installs or upgrades the `.deb` gets it; whoever added
   the repository by hand downloads the keyring again (the README commands).
6. Delete the temporary `GNUPGHOME` (`shred` the exported files).

## Replace the subkey (rotation, or if it may have leaked)

Publish the new subkey **before** signing with it, or users who have not upgraded will not trust the repository:

1. Add a new signing subkey to the primary key (`gpg --quick-add-key PRIMARY_FINGERPRINT ed25519 sign 2y`).
2. Put the new public key in `packaging/apt/` and release: the repository is still signed by the old subkey, and
   the package now carries both.
3. Wait until most people have upgraded (days or weeks; sooner if the old subkey leaked, and then accept that
   some will have to download the keyring again).
4. Replace `APT_SIGNING_KEY` and `APT_SIGNING_KEY_ID` with the new subkey, release again.
5. Revoke the old subkey (`gpg --edit-key`, `key N`, `revkey`), export the public key and release it.

If the **primary** key leaks (it should never leave the backup), publish its revocation certificate, say so in the
README and start again with a new key; every user then has to add the new keyring by hand.
