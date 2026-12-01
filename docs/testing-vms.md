# Testing in virtual machines

macOS and Windows are tested on a Linux host in [quickemu](https://github.com/quickemu-project/quickemu)
VMs. The scripts in `scripts/vm/` create, start, provision and test them. Everything about a VM lives
in `VM_DIR` (default `~/vms`), outside the checkout, so `git clean` never touches it.

## What you need

- quickemu and quickget: your distribution's package, or on hosts without one (Fedora atomic such as
  Bluefin) `scripts/vm/vm-box.sh create`, a distrobox with quickemu that the VM scripts use on their own
- KVM (`/dev/kvm` readable by your user)
- About 80 GB free per VM, 150 GB for both
- A macOS VM only on Apple hardware, if you want to follow Apple's license terms

## Create and start

```bash
scripts/vm/create-vms.sh windows
```

```bash
SHOW=1 scripts/vm/start-vm.sh windows
```

The first start needs a window (`SHOW=1`) to finish the installer. Later starts run without one and
print the `ssh` command. Each VM has its own SSH port on the host:

| VM | quickget name | SSH port | User |
| --- | --- | --- | --- |
| macOS | `macos-sonoma` | 22220 | the user you create (`MACOS_USER`, default your host user name) |
| Windows | `windows-11` | 22221 | `Quickemu` (made by the unattended install, password `quickemu`) |

`MACOS_RELEASE`, `WINDOWS_RELEASE`, `MACOS_SSH_PORT` and `WINDOWS_SSH_PORT` change the defaults.

## First boot, by hand

macOS: pick "macOS Base System" in the boot menu, use Disk Utility to erase the largest disk as APFS,
reinstall macOS, then create a user. In System Settings, General, Sharing, turn on Remote Login. Copy
your key from the host:

```bash
ssh-copy-id -i ~/vms/vm_ed25519 -p 22220 "$USER"@127.0.0.1
```

Windows: the install runs on its own. `create-vms.sh` adds a first-logon step that installs the
OpenSSH server and authorizes the test-VM key (`~/vms/vm_ed25519`, made on first use), so once the
desktop appears, `scripts/vm/provision-windows.sh` can connect. For a VM created before that step
existed, run this in an administrator PowerShell in the VM:

```powershell
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
Start-Service sshd; Set-Service sshd -StartupType Automatic
```

Then put the test-VM public key (`~/vms/vm_ed25519.pub`) in the administrators' key file:

```powershell
Set-Content C:\ProgramData\ssh\administrators_authorized_keys '<your public key>'
icacls C:\ProgramData\ssh\administrators_authorized_keys /inheritance:r /grant Administrators:F /grant SYSTEM:F
```

## Provision and test

```bash
scripts/vm/provision-windows.sh
```

```bash
scripts/vm/test-in-vm.sh windows e2e
```

Provisioning installs the toolchains (Homebrew, Node 22 and Rust on macOS; Git, Node LTS, Rust and the
MSVC build tools on Windows) and can be run again. `test-in-vm.sh` copies the checkout without
`target/`, `node_modules/` and `.git/` to `~/pwwv` in the VM, runs `scripts/setup.sh` and then the
suite you name (default `all`).

## Stop, reset, remove

| Task | Command |
| --- | --- |
| Shut down cleanly | `scripts/vm/stop-vm.sh windows` |
| Power off | `scripts/vm/stop-vm.sh windows --force` |
| Snapshot before a risky change | `quickemu --vm ~/vms/windows-11.conf --snapshot create clean` |
| Go back to it | `quickemu --vm ~/vms/windows-11.conf --snapshot apply clean` |
| Delete the VMs | `scripts/clean.sh --vms` (asks first) |

Snapshot after provisioning, so a broken VM is one command away from a working one.

## Isolation

- The VMs use QEMU user-mode networking: they reach the internet through the host, and nothing on
  your network can reach them except the forwarded SSH port.
- QEMU listens on that port on every interface. `start-vm.sh` warns when it does and prints a
  firewalld rule that limits it to this machine. Bluefin's default zone allows high ports from the
  LAN, so add the rule there.
- Inside user-mode networking the guest can reach services on the host's `127.0.0.1` through
  `10.0.2.2`. Do not run anything on the host's loopback that a test VM should not see.
- Nothing is shared with the host except the copy `test-in-vm.sh` sends. No folders are mounted.
