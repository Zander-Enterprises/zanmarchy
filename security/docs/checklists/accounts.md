# Critical accounts checklist

Go through this list, tick what's true, then update the date below. The audit
warns when this is older than 90 days.

Last reviewed: never

**Terms**
- **Security key / passkey (FIDO2):** a physical key (YubiKey) or a passkey you
  tap to log in. Can't be phished.
- **TOTP:** 6-digit codes from an authenticator app. Better than SMS, but phishable.
- **Recovery codes:** one-time codes for when you lose your keys. Store them
  offline (printed, or in the password manager's secure notes), never in this repo.

Buy **two** YubiKeys and register both everywhere; keep one somewhere safe away
from your desk. One key alone means losing it locks you out.

| Account | 2 security keys registered | SMS 2FA removed | Recovery codes stored offline | Unique password in manager | Notes |
|---|---|---|---|---|---|
| Password manager itself | ☐ | ☐ | ☐ | n/a | The master key to everything; protect it first |
| Primary email (Google) | ☐ | ☐ | ☐ | ☐ | Password resets for everything go here |
| GitHub | ☐ | ☐ | ☐ | ☐ | Also review: Settings → Applications, tokens, SSH keys |
| GitHub organizations | ☐ | n/a | n/a | n/a | Org setting: require 2FA for all members |
| Payments (e.g. Stripe) | ☐ | ☐ | ☐ | ☐ | Also review team members and API keys |
| Hosting and DNS (e.g. Vercel) | ☐ | ☐ | ☐ | ☐ | DNS control = can take over domains and email |
| Domain registrar (where the domains are bought) | ☐ | ☐ | ☐ | ☐ | Turn on registrar lock / transfer lock |
| Database host (e.g. Supabase) | ☐ | ☐ | ☐ | ☐ | Also review org members and service keys |
| Tailscale | ☐ | ☐ | ☐ | ☐ | Controls who can SSH into your machines |
| Cloud storage | ☐ | ☐ | ☐ | ☐ | Your synced files |
| Apple / Microsoft account | ☐ | ☐ | ☐ | ☐ | Device recovery, BitLocker recovery key lives here |
| Bank / payroll | ☐ | ☐ | ☐ | ☐ | |
| Phone carrier | n/a | n/a | n/a | ☐ | Set a port-out PIN (stops SIM-swap attacks) |

## Also
- [ ] Phone: screen lock, OS updates on, authenticator app backed up
- [ ] Old devices removed from each account's "active sessions" list
- [ ] Password manager chosen and noted here: ____________
