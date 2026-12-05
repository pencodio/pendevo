# Making a release

How the owner publishes a PenDevo release (roadmap milestone 27). Every release zip is signed
with the owner's minisign key; PenDevo's self-update installs only a zip whose signature checks
out against the public key built into PenDevo
(`RWTvW4yAQlLFG75FNd7t9N7jNENXXFU9GcA+9l57hMIA1m//VnaS56RZ`, key id 1BC55242808C5BEF).

## Once per PC

- Install minisign: `winget install --id jedisct1.minisign -e`, then open a new terminal.
- The secret key is `D:\setup\sshkey\pendevo_sign\pendevo.key` (another path works with
  `-SecretKey`). It never goes into the repository.

## Steps

1. Set the new version in the root `Cargo.toml` (`[workspace.package] version`), commit it.
2. In a terminal at the repository root:
   ```
   powershell -ExecutionPolicy Bypass -File scripts/make-release.ps1
   ```
   It builds the release, runs `scripts/check-release.ps1`, makes the zip and asks for the key's
   password when minisign signs. `-SkipSign` tries everything except the signature; never publish
   such a build, PenDevo refuses it.
3. In `target\dist\` it leaves:
   - `pendevo-<version>-windows-x64.zip`: `pendevo.exe`, `pendevo-cli.exe`, `OFL.txt`;
   - `pendevo-<version>-windows-x64.zip.minisig`: the signature; its trusted comment is
     `version:<version> file:pendevo-<version>-windows-x64.zip`;
   - `pendevo-<version>-windows-x64.json`: version, file name, size and SHA-256;
   - `pendevo-<version>-windows-x64.sha256.txt`: SHA-256 of `pendevo.exe` and of the zip;
   - `pendevo-<version>-release-notes.md`: the release description.
4. Optional check: `minisign -Vm target\dist\pendevo-<version>-windows-x64.zip -P RWTvW4yAQlLFG75FNd7t9N7jNENXXFU9GcA+9l57hMIA1m//VnaS56RZ`.
5. On GitHub, Releases → Draft a new release: tag `v<version>`, title `PenDevo <version>`, paste
   the release notes (add what changed), upload the zip, the `.minisig`, the `.json` and the
   `.sha256.txt`. Leave "Set as a pre-release" off for a release users should get; PenDevo skips
   pre-releases. Publish.

The script never uploads anything, so nothing reaches users until step 5.

## Keep the key safe

- Back up `pendevo.key` and its password in two separate places (for example an offline USB
  drive and a password manager). Without them no update can ever be signed again for the PenDevo
  copies already installed: they only trust this key.
- If the key is lost or may have been copied, stop publishing, make a new key pair, put the new
  public key into PenDevo (`RELEASE_PUBLIC_KEY` in `crates/core/src/update/signature.rs`) and tell
  users to download that release by hand.
