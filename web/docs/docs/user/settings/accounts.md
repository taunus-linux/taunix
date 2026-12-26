---
sidebar_position: 2
title: Accounts
---

# Accounts

Accounts connect the device to online services. Their passwords and tokens stay in one system service on the
device; apps only see the account's name and its calendars.

| Account | For | You need |
|---|---|---|
| iCloud | iCloud calendars | Your Apple ID and an [app-specific password](https://support.apple.com/en-us/102654) |
| CalDAV | Any CalDAV calendar server | Server address, user name, password |
| Google | Google Calendar (read-only) | Sign in with Google on the device |
| Calendar link | A published calendar (`.ics`) | The link |
| Microsoft | Outlook / Exchange Online calendars | Sign in on another device with the code shown |
| Home Assistant | Smart home, voice commands | Server address and a long-lived access token |
| Claude | The [voice assistant](../apps/voice) | An Anthropic API key |
| Ollama | The voice assistant and Chat, with your own model server | Its address |

Calendars sync every 15 minutes, and right away when you add an account. Tap an account to choose its calendars or
remove it.
