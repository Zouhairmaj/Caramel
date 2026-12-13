import { createFileRoute } from "@tanstack/react-router";
import {
  B,
  Callout,
  CodeBlock,
  Code,
  Command,
  DocLink,
  DocsLayout,
  ExtLink,
  H1,
  H2,
  Lead,
  P,
  Questions,
  Step,
  Steps,
  docJsonLd,
} from "../components/docs/Docs";
import { docPage } from "../lib/docs";
import { SYNOLOGY_SOURCE } from "../lib/install-commands";
import { seo } from "../lib/seo";
import { GITHUB_URL } from "../lib/site";

// Checked against packaging/synology/build-spk.sh (port 8098, privilege « run-as: package »
// with no username: DSM names the package user after the package, « Caramel », per the
// Synology Developer Guide › Privilege Config), routes/filesystem.rs (« Caramel is not
// allowed to open this folder ») and the SynoCommunity permissions guide for the DSM 7
// labels (Control Panel › Shared Folder › Edit › Permissions › System internal user).
// Checked on a DS223j (DSM 7): the system user « Caramel » is listed with Read only on a
// shared folder. Caramel writes its caches in its own folder: Read only is enough.

const PATH = "/docs/install/synology";
const page = docPage(PATH);

// Video chip (CAR-317): checked against build-spk.sh (chip/ build, caramel.env, conf/resource
// "video-driver") and routes/hls.rs (the one-time log line). Never run on an Intel Synology.

const FAQ = [
  {
    question: "Does Caramel need Docker on a Synology NAS?",
    answer: "No. Caramel is a native DSM 7 package, installed from Package Center with the Caramel package source.",
  },
  {
    question: "Why can't Caramel see my films folder?",
    answer: "DSM only lets a package open the shared folders you allow. Give the system internal user Caramel Read only access to the shared folder in Control Panel › Shared Folder › Edit › Permissions.",
  },
  {
    question: "Does Caramel need write access to my media?",
    answer: "No. Caramel keeps its database, posters and caches in its own package folder. Read only on your media folders is enough.",
  },
];

export const Route = createFileRoute("/docs_/install_/synology")({
  head: () =>
    seo({
      title: page.title,
      description: page.description,
      path: PATH,
      jsonLd: docJsonLd({
        path: PATH,
        howTo: {
          name: "Install Caramel on a Synology NAS",
          steps: [
            { name: "Add the package source", text: `In Package Center › Settings › Package Sources, add ${SYNOLOGY_SOURCE}.` },
            { name: "Install Caramel", text: "Install Caramel from the Community tab of Package Center." },
            {
              name: "Give Caramel access to your media folders",
              text: "In Control Panel › Shared Folder, edit each media folder and give the system internal user Caramel Read only access.",
              url: "#folder-access",
            },
            { name: "Open Caramel", text: "Open http://<your NAS address>:8098 and finish the first launch." },
          ],
        },
        faq: FAQ,
      }),
    }),
  component: SynologyPage,
});

const toc = [
  { id: "install", label: "Install" },
  { id: "folder-access", label: "Give Caramel access to your folders" },
  { id: "video-chip", label: "Video chip" },
  { id: "manual-install", label: "Manual install" },
  { id: "questions", label: "Questions" },
];

function SynologyPage() {
  return (
    <DocsLayout path={PATH} toc={toc}>
      <H1>Install Caramel on a Synology NAS</H1>
      <Lead>DSM 7, on ARMv8 or x86_64 models. No Docker: Caramel is a native package with its own package source.</Lead>

      <H2 id="install">Install</H2>
      <Steps>
        <Step n={1} title="Add the package source">
          In <B>Package Center</B>, open <B>Settings</B>, then <B>Package Sources</B>, and add this address:
          <Command command={SYNOLOGY_SOURCE} prompt="" phone={"https://caramel.video/\nsynology"} />
        </Step>
        <Step n={2} title="Install Caramel">
          Caramel now appears under <B>Community</B> in Package Center. Install it. Updates arrive there too.
        </Step>
        <Step n={3} title="Give it access to your media folders">
          DSM keeps packages out of your shared folders until you let them in. See{" "}
          <DocLink to={PATH} hash="folder-access">
            Give Caramel access to your folders
          </DocLink>
          .
        </Step>
        <Step n={4} title="Open it">
          Open <Code>http://&lt;your NAS address&gt;:8098</Code> in a browser, or click Caramel in the DSM main menu. Then follow{" "}
          <DocLink to="/docs/first-launch">First launch</DocLink>.
        </Step>
      </Steps>

      <H2 id="folder-access">Give Caramel access to your folders</H2>
      <P>
        On DSM 7, Caramel runs as its own system user, named <B>Caramel</B>. It can only read the shared folders you allow. Do this once for
        each shared folder that holds films or series (for example <Code>video</Code>):
      </P>
      <Steps>
        <Step n={1} title="Open the shared folder's permissions">
          In DSM, open <B>Control Panel › Shared Folder</B>, select the folder and click <B>Edit</B>. Open the <B>Permissions</B> tab.
        </Step>
        <Step n={2} title="Show the system users">
          In the list at the top of the tab, choose <B>System internal user</B>. Caramel is listed there, not with your regular users.
        </Step>
        <Step n={3} title="Allow Read only">
          Tick <B>Read only</B> on the <B>Caramel</B> row, then save.
        </Step>
      </Steps>
      <Callout title="Read only is enough">
        Caramel never writes in your media folders. Its database, posters, subtitles it extracts and preview thumbnails all stay in its own
        package folder.
      </Callout>
      <P>
        Without this access, the folder browser of the first launch says <B>Caramel is not allowed to open this folder</B>, and a scan
        finds no titles in it. Give the access, then scan the library again from Settings.
      </P>

      <H2 id="video-chip">Video chip on Intel models (experimental)</H2>
      <Callout title="Not tested on a real NAS yet" warn>
        New in 0.5.0-beta.5. No Intel Synology was available to try it, so it stays off until you turn it on. When the chip does not
        open, Caramel converts with the processor as before.
      </Callout>
      <P>
        Caramel only converts a video when the player cannot read it (see <DocLink to="/docs/formats">Formats</DocLink>). On a model
        with an Intel video chip (DS224+, DS423+, DS920+, DS918+ and the like) and DSM 7.2 or newer, the chip can do the encoding.
        The x86_64 package brings the Intel drivers with it and asks DSM for access to the chip: nothing else to install. ARM models
        such as the DS223j have no chip Caramel can use.
      </P>
      <P>
        To turn it on, open <B>Settings › Playback</B> in Caramel: the <B>This server</B> card shows the chip it found. Turn on{" "}
        <B>Convert video with the chip</B>, then stop and start Caramel in Package Center: the package starts the build that loads
        the chip drivers only at start-up.
      </P>
      <P>
        After the restart, the same card says whether the chip is used, and at the first conversion Caramel's log (
        <Code>/var/packages/Caramel/var/caramel.log</Code>) says which chip it uses, or why none opened. If it works for you, or does
        not, please <ExtLink href={`${GITHUB_URL}/issues`}>tell us on GitHub</ExtLink> with that line and your model. To turn it off
        again, use the same switch.
      </P>
      <P>
        Over SSH, <Code>echo CARAMEL_TRANSCODE_HW=1 | sudo tee /var/packages/Caramel/var/caramel.env</Code> (or <Code>=0</Code>)
        does the same and wins over the switch, which Settings then shows locked.
      </P>

      <H2 id="manual-install">Manual install</H2>
      <P>
        The .spk files for ARMv8 and x86_64 are attached to every <ExtLink href={`${GITHUB_URL}/releases`}>GitHub release</ExtLink>, for{" "}
        <B>Package Center › Manual Install</B>.
      </P>

      <Questions items={FAQ} />
    </DocsLayout>
  );
}
