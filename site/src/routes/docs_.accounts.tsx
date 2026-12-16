import { createFileRoute } from "@tanstack/react-router";
import { B, Callout, DocLink, DocsLayout, Figure, H1, H2, Lead, P, Step, Steps, docJsonLd } from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { seo } from "../lib/seo";

// Checked against web/src/components/settings/UsersPanel.tsx, auth.rs (Argon2)
// and login_limit.rs (failed sign-ins).

const PATH = "/docs/accounts";
const page = docPage(PATH);

export const Route = createFileRoute("/docs_/accounts")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Add a family member to Caramel",
          steps: [
            { name: "Open Settings › Users & Family", text: "As an admin, click Add Profile." },
            { name: "Name, username, password, role", text: "The password needs at least 8 characters. Member watches; Admin also manages the server." },
            { name: "Give them the address and their login", text: "They sign in in the web app, Infuse or a Jellyfin app." },
          ],
        },
      }),
    }),
  component: AccountsPage,
});

const toc = [
  { id: "add-someone", label: "Add someone" },
  { id: "reset-or-remove", label: "Reset or remove" },
  { id: "playback-settings", label: "Sound and subtitles" },
  { id: "active-streams", label: "Who is watching" },
];

function AccountsPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Accounts for family and friends</H1>
      <Lead>One profile per person, managed by the admin, all stored on your server.</Lead>
      <P>
        Each person gets a profile with its own watch history, resume points, watched marks and preferences. Everyone signs in with their own
        username and password, in the web app and in <DocLink to="/docs/players">Infuse or a Jellyfin app</DocLink>.
      </P>

      <H2 id="add-someone">Add someone</H2>
      <Steps>
        <Step n={1} title="Open Settings › Users & Family">
          As an admin, click <B>Add Profile</B>.
        </Step>
        <Step n={2} title="Name, username, password, role">
          The username is what they type to sign in. The password needs at least 8 characters. <B>Member</B> watches; <B>Admin</B> also
          manages libraries, settings and profiles.
        </Step>
        <Step n={3} title="Give them the address and their login">
          At home, the address is the one you use yourself. Away from home, see <DocLink to="/docs/remote-access">Remote access</DocLink>.
        </Step>
      </Steps>
      <Figure
        src="/img/docs/accounts-users.webp"
        phoneSrc="/img/docs/accounts-users-phone.webp"
        width={1440}
        height={900}
        alt="Caramel Settings, Users & Family: one row per profile with its username and an Edit button, and an Add Profile button."
        caption="Settings › Users & Family, one row per profile."
      />

      <H2 id="reset-or-remove">Reset a password or remove a profile</H2>
      <P>
        Click <B>Edit</B> on their row: set a new password, or <B>Remove Profile</B> (click twice to confirm).
      </P>
      <Callout title="Security">
        Passwords are hashed with Argon2, and repeated failed sign-ins are blocked for a while. Every page, API call and stream needs a
        signed-in user.
      </Callout>

      <H2 id="playback-settings">Sound and subtitles, for each profile</H2>
      <P>
        Each profile keeps its own switches in <B>Settings › Playback</B> and <B>Settings › Subtitles &amp; Audio</B>, on every browser it
        signs in from. They choose how a film starts in the web app:
      </P>
      <P>
        <B>Prefer original audio language</B> starts in the film&apos;s original language, as given by TMDB, when the file has that track;
        off, in your browser&apos;s language. <B>Enable subtitles automatically</B> shows subtitles in your browser&apos;s language when the
        sound is in another one, and only forced subtitles (foreign lines) when it is in yours; off, only forced subtitles show.{" "}
        <B>Prefer Direct Play</B> plays the file as it is when the browser can; off, the server converts the video to H.264 when it can convert that film (otherwise it still plays as it is). You can still
        pick any track in the player&apos;s <B>Audio &amp; Subtitles</B> panel, and in a series the next episodes keep what you picked.
      </P>
      <Callout title="Good to know">
        These switches are for the Caramel web app. Infuse and Jellyfin apps use their own settings. A film added before this version gets
        its original language at the next library scan; until then it starts on the file&apos;s default track.
      </Callout>

      <H2 id="active-streams">See who is watching, and stop a stream</H2>
      <P>
        <B>Settings › Active Streams</B> (admins only) lists every film playing right now, in the web app or in a Jellyfin app, refreshed every 2
        seconds. Each one shows who watches, on which device and player, over which network, how it is sent (<B>Direct play</B>, <B>Remux</B> or{" "}
        <B>Conversion</B>, with any converted audio or video, and a Dolby Vision 7 film rewritten as 8.1), the subtitle track on screen
        when the player says it (in the web app, <B>Off</B> also when a track cannot be drawn), and whether the server
        keeps up: the seconds of film ready ahead and the preparation speed, which must stay above 1×. In <B>Direct play</B>, where the
        player keeps its own buffer, it shows the film&apos;s average bitrate, what is sent now and how much was sent so far.
      </P>
      <P>
        <B>Logs</B> shows what happened to that stream only (segments prepared, asked again, buffer running low…). <B>Graph</B> draws the whole
        session: the buffer and the preparation speed when Caramel prepares the film, or the megabits per second sent in{" "}
        <B>Direct play</B>, where the player reads the file and keeps its own buffer. Its <B>Copy</B> button copies the numbers as plain text, ready to paste into a spreadsheet or an AI chat. <B>Stop</B> ends
        the stream for 10 minutes, with an optional message.
      </P>
      <Callout title="What Caramel cannot know">
        Apps do not say whether they use Wi-Fi or Ethernet, nor their operating system: the page shows the network kind (local, Tailscale,
        Internet) and guesses the system from the app or the browser, marked <B>detected</B>. The stop message shows in the Caramel web app;
        Jellyfin apps such as Infuse or Wholphin show a playback error instead. These details stay in the server&apos;s memory and are never
        sent anywhere.
      </Callout>
    </DocsLayout>
  );
}
