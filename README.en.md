# Mail Dowze

**Your email, as a messenger.** Mail Dowze connects to your mailboxes and shows them the way WhatsApp, Signal or iMessage would: one person, one conversation.

[Lire en français](README.md) · [Project plan](docs/PLAN.md) · [Architecture](docs/ARCHITECTURE.md) · [Development](docs/DEVELOPPEMENT.md) (these documents and the app are in French)

> [!WARNING]
> Work in progress, not ready for daily use. The app reads and sends mail, but it has only been tried with test mailboxes so far. Installers are not signed yet: macOS and Windows show a warning the first time you open the app.

## The idea

- **One conversation per person or company**, even across several addresses.
- **Text bubbles and attachments**, without email layouts.
- **No spam folder.** Unknown senders land in "Requests", where you add or block them.
- **The app warns, you decide.** A sender whose identity is unproven is flagged and kept apart.
- **Your mail stays with you.** The app talks directly to your mailbox, with no server in between.

## What works

| | Status |
|---|---|
| Full history and live new mail over IMAP | ✅ |
| Mail from the provider's spam folder, sorted into "Requests" | ✅ |
| Read state synced both ways | ✅ |
| Contacts with several addresses, grouping by company | ✅ |
| Sender checks (SPF, DKIM, DMARC), blocking, trusting | ✅ |
| Several mailboxes, together or one at a time | ✅ |
| Encrypted local database, passwords in the system keychain | ✅ |
| Sending: text, photos, files, quoted replies, 5 s to undo | ✅ |
| Offline sending: the message leaves when the connection is back | ✅ |
| Voice messages recorded in the app | ✅ |
| Group conversations | ✅ |
| Archive and delete, also in the original mailbox | ✅ |
| Sign-in through Google's and Microsoft's own page (Outlook) | ✅ ready, app registration still needed ([docs/OAUTH.md](docs/OAUTH.md)) |
| Notifications, receiving with the window closed, single instance | ✅ |
| Open at login (option, off by default) | ✅ |
| New version notice | ✅ |
| Installers for Mac, Windows and Linux ([docs/INSTALLER.md](docs/INSTALLER.md), in French) | ✅ unsigned |
| Blue badge: 116 companies in a signed list ([docs/BADGE.md](docs/BADGE.md)) | ✅ |
| Phone access, served by the computer ([docs/TELEPHONE.md](docs/TELEPHONE.md)) | ✅ text only |

Sync is tested against a local mail server. The major services (Gmail, iCloud, Yahoo, Infomaniak, GMX, Bluewin, Proton through Bridge) are set up in the app but still need full testing.

## Try it

You need stable [Rust](https://rustup.rs). On a Mac:

```bash
scripts/app-mac.sh --release
```

```bash
open "target/release/Mail Dowze.app"
```

**Essayer avec de faux messages** opens a demo without connecting a mailbox.

## License

[MIT](LICENSE). Mail service names and logos belong to their owners; Mail Dowze is not affiliated with any of them.
