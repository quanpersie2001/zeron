# Desktop builds

Push to master to build macOS (Apple Silicon), Linux (x86_64 and ARM64)
and Windows (x86_64). To build just one desktop platform, run Desktop release
from Actions and enter `macos`, `linux` or `windows`. Download packages from
the run's Artifacts section. On macOS, extract the artifact and open its DMG.

No update hostname, Cloudflare credentials or mobile signing accounts are
required. macOS builds use ad hoc signing without Developer ID credentials.
The CI planner skips iOS and Android unless CI_MOBILE_ENABLED is set to true.

Desktop versions follow the release workflow run number. Run 1 builds 1.0.1,
and run 10000 builds 1.1.0. The workflow sets DESKTOP_VERSION and
DESKTOP_ENGINE_VERSION automatically.

## Optional R2 publishing

Leave DESKTOP_UPDATE_URL unset for artifact-only builds. The desktop and
engine updaters stay disabled. To enable stable updates later, attach a
public HTTPS hostname to the root of a dedicated R2 bucket. Bypass caching
for manifest.json and latest.txt.

Set these GitHub Actions repository variables.

| Variable | Value |
| --- | --- |
| DESKTOP_UPDATE_URL | Public origin such as `https://updates.example.com` without a path or trailing slash |
| R2_RELEASE_BUCKET | Bucket name |
| CLOUDFLARE_ACCOUNT_ID | Account that owns the bucket |

Create an R2 token with Object Read & Write limited to this bucket. In
the cloudflare environment, store the Access Key ID as R2_ACCESS_KEY_ID
and the Secret Access Key as R2_SECRET_ACCESS_KEY. Restrict deployments
to master. Set CLOUDFLARE_ACCOUNT_ID last to enable publishing. Manual builds only produce artifacts. Pushes to master publish the
packages after the desktop builds and compatibility checks pass.

Install the first build with the update URL manually. Subsequent builds can
be installed from Settings → About & updates. Keep the hostname stable.
