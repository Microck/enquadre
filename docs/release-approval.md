# Approving a release

Pushing a `v<version>` tag runs `.github/workflows/release.yml`. The workflow builds every package, uploads them as one `candidate` artifact, and stops at the `release` environment. Nothing reaches the releases page or in-app updates until you approve. Signed-in GitHub users can still download the artifact from the run, because the repository is public.

After approval, the workflow checks the packages against `SHA256SUMS.txt`, signs that file when `MINISIGN_SECRET_KEY` is set, and publishes the same bytes.

## Set up the environment once

The workflow refuses to build a tag until the `release` environment has a required reviewer. To add Microck as the reviewer and allow only version tags:

```sh
gh api -X PUT repos/Microck/enquadre/environments/release --input - <<JSON
{"reviewers": [{"type": "User", "id": $(gh api users/Microck --jq .id)}],
 "prevent_self_review": false,
 "deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}}
JSON
gh api -X POST repos/Microck/enquadre/environments/release/deployment-branch-policies \
  -f name='v*' -f type=tag
```

`prevent_self_review` stays off because the person who pushes the tag is also the approver.

## Test the candidate

Defender can flag an installer when someone launches it, even if a file scan finds nothing. Launch each installer to test it.

1. Download the candidate into an empty folder with `gh run download <run-id> -R Microck/enquadre -n candidate`. Run `sha256sum --check SHA256SUMS.txt` there.
2. Start a fresh Windows VM. Turn on Defender's real-time protection, cloud-delivered protection and automatic sample submission, then update its definitions.
3. Copy in the installer for the VM's architecture. Mark it as downloaded, because a file copied into the VM lacks the mark a browser adds:

   ```powershell
   Set-Content .\enquadre-<version>-windows-<arch>-Setup.exe -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
   ```

4. Sign in as a normal user and launch the installer from Explorer. A `SYSTEM` task can miss detections. Finish the installation, start Enquadre, and take one capture.
5. Start a second fresh VM and set up Defender as in step 2. Install the previous release. Run the new installer with `/S /RELAUNCH`, the arguments that in-app updates use. Check that Enquadre restarts with the new version.
6. In both VMs, check that `Get-MpThreatDetection` in an administrator PowerShell lists no detection for Enquadre.

Repeat for the other architecture. Arm64 Windows can run the x64 installer, but only Windows on Arm can run the arm64 one.

## Approve or reject

Open the workflow run and choose **Review deployments**. In the comment, record the installer hashes, the Defender definition version and the result.

- **Clean:** approve.
- **Flagged:** leave the run waiting. Submit that exact installer to [Microsoft](https://www.microsoft.com/en-us/wdsi/filesubmission) as a false positive. Test it again after Microsoft clears it, then approve. GitHub fails a job that waits longer than 30 days.
- **Replaced by a newer release:** reject. The workflow refuses to publish a version older than the latest release.
- **Needs a code change:** reject. Raise the version and push a new tag.

Do not choose **Re-run all jobs** on a tested candidate. It rebuilds every package, so your test results no longer apply. **Re-run failed jobs** keeps the builds that passed.

## After publication

Download the Windows installers from the public release page in a browser. Compare their hashes with the ones you approved, and launch them once more.
