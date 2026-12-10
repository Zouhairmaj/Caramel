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
    </DocsLayout>
  );
}
