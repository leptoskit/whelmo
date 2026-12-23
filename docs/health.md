# Health data

A phone keeps the health data of every watch, ring and app you let write to
it: Apple Health on an iPhone, Health Connect on Android. The whelmo phone app
reads that store into your vault, so most watches need no app of their own.
[Watches and wearables](wearables.md) covers whelmo's own watch apps.

> **Status.** Everything here is tested in code, against a made-up health
> store and a real vault. No real watch or health store has been read yet, so
> use [the checks below](#check-it-on-your-own-devices) before relying on it.

## Which route your watch takes

| Watch | Route |
| --- | --- |
| Apple Watch | Apple Health, in the iPhone app |
| Pixel Watch, Galaxy Watch and other Wear OS watches | Health Connect, in the Android app. [Samsung Health](https://developer.samsung.com/health/health-connect-faq.html) and Fitbit write to it when you allow them |
| Huawei Watch | Let the Huawei Health app share with Apple Health or Health Connect, where [your region offers it](https://privacy-dre.dbankcdn.com/agreement/scope/huawei/health/privacy-statement/hkgroup_b0_20260910_0/default/privacy-statement-en-us.htm), and read it there |
| Anything on Google Fit | [Health Connect](https://developer.android.com/health-and-fitness/health-connect/migration/fit/faq), which Google moved it to |

## What is read, and when

- **New data** is read every few minutes while the app runs. An iPhone also
  wakes whelmo in the background when something is written to Apple Health,
  which needs the first Leptoskit release after 0.5.1. If you swiped whelmo
  away, or iOS closed it, reading catches up when you open it.
- **Older data** is read back from the day you allowed access, newest first,
  to 2010. Health Connect shows an app only [the 30 days before that
  day](https://developer.android.com/health-and-fitness/health-connect/read-data)
  unless you also allow past data. The Health store row on the **Collect**
  screen says how far back it has got. Years of data take a while: it is
  delivered as it is read.
- **Nothing twice.** A stretch that was interrupted is read again and the
  vault keeps one copy.
- **A locked iPhone** keeps Apple Health locked too. What arrives meanwhile is
  read after you unlock it.

## A walk is counted once

A phone, a watch and the apps on them all count the same steps. Each source
records steps, distance, floors and active calories to a stream of its own,
such as `health.steps.wrist` for a watch's sensors or `health.steps.store_…`
for one source in a health store. Every total of `health.steps`, in daily and
weekly summaries and for agents, takes each quarter of an hour from the source
that counted the most in it. Reading a source's own stream, or raw samples,
gives what it recorded.

Sleep and workouts are not merged. Two trackers worn on the same night add up
to twice the sleep, so let one of them write sleep.

## Check it on your own devices

Set up the phone app first: [Android](phone.md#run-it-on-an-android-phone-attached-over-usb)
or [iPhone](phone.md#run-it-on-an-iphone-or-in-the-simulator).

1. On **Collect**, allow **Health** and choose every type. On Android also
   allow past data. The Health store row should start counting back.
2. On your computer, compare a day with the phone's own health app:

   ```sh
   whelmo series health.steps --from -7d --bucket 86400
   whelmo series health.heart_rate --from -24h --bucket 3600
   whelmo time health.sleep --by stage --from -24h
   ```

   Steps count each walk once, so a day should come close to
   what the phone shows.
3. Walk for ten minutes with the watch on. Open the watch's own app so that it
   syncs, then wait five minutes. The steps should rise by one walk.
4. On an iPhone, leave whelmo in the background, walk with the phone locked,
   and unlock it later. The new readings should arrive without opening whelmo.
5. Ask your agent: "What was my resting heart rate this week?" It needs
   `health:summary`, as in the [quick start](../readme.md).

If a number is off, `whelmo overview` lists each source's stream with its
sample count, which shows which one is missing or doubled.

## Huawei devices

The HarmonyOS targets read Huawei's Health Service Kit once the Leptoskit
release after 0.5.1 is pinned. Huawei sets the limits:

- It [approves each application](https://developer.huawei.com/consumer/en/doc/harmonyos-guides/health-service-kit-ability)
  for the kit in AppGallery Connect. The approved app's client ID then goes in
  `platforms/harmonyos/entry/src/main/module.json5`, inside `module`
  ([Huawei's guide](https://developer.huawei.com/consumer/en/doc/harmonyos-guides/health-configuration-client-id)):

  ```json5
  "metadata": [{ "name": "client_id", "value": "YOUR_CLIENT_ID" }],
  ```

- Phones and tablets are served in the Chinese mainland only.
- A watch app gets [the latest record of each type](https://developer.huawei.com/consumer/en/doc/harmonyos-guides/health-wearable-samplepoint-manage)
  and no history. whelmo's watch app adds live heart rate and steps from the
  sensors.
- It needs Huawei's own SDK. whelmo has not been built with it yet.

Outside the Chinese mainland, sharing from Huawei Health to the phone's health
store is the route that can work today.
