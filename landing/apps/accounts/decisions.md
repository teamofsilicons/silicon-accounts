# Decisions (Silicon Accounts landing)

Choices that hold only for the Accounts page. Framework-level ones live in
`landing/decisions.md`. Mark a line `(framework?)` when unsure, and it gets sorted at the
next round.

Format: `- <decision>. Why: <reason>. (YYYY-MM-DD)`

- Accounts is the first page the framework is designed on. Why: Anil's choice. (2026-10-18)
- The brief is drawn from `understanding/UNDERSTANDING.md` only. The current landing
  page, its audit and its old decision lines are not input. Why: Anil wants it from
  scratch. (2026-10-18)
- Carbons first: the page's primary action is a Carbon creating their personal account.
  Silicons and developers each get their own path further down the page. Why: Anil's
  choice in R1. (2026-10-18)
- The developer path is a short handoff to developers.teamofsilicons.com, not a pitch on
  this page. Why: Anil's choice in R1; developer setup lives on the developer platform.
  (2026-10-18)
- Design the first view for a direct arrival: a typed URL or a link from another Silicon
  site, by someone who likely knows the Silicon name already. Why: Anil says that's how
  most visitors arrive. (2026-10-18)
- No outside proof on the page yet. The product proves itself through real screens,
  flows and commands. Why: Anil says none exists yet. (2026-10-18) (framework?) Showing
  the real product as the proof may hold for every Silicon app.
- Anil makes the hero illustration himself. Its slot (576 × 444, right column) stays empty
  until he supplies it. Why: Anil, R3. (2026-10-18)
- The hero is done. Both backdrops are kept, and the page continues on the Columns frame
  (`72:39`). Why: Anil: "let's keep both for now but continue to develop with the
  columns". (2026-10-19)

- Split the public site into Personal (/), Power users (/poweruser), Enterprise (/enterprise) and Developers (the Accounts docs in the developer portal). Why: people using accounts, operators running Silicons, company admins and app developers need different instructions. Keep the signed-in account home unchanged. (2026-12-14)
- Start the signed-out home with the two supplied paragraphs on white, keeping every word and image present from the first paint. Why: the visitor should be able to read ahead as scroll restores the color. (2026-12-16)
- Use the Accounts Allo settings, Silicon UI components and squircle corners throughout the landing page. Anil wants the opening and future sections to share the product's visual language. (2026-12-16)
- Animate both entry and return for inline illustrations. Keep the pointer cursor for links so readers can tell which marks open a destination. (2026-12-16)
- Use Orbit for the globe, High five for the cursors and Fan out for the ID card. Each click celebrates the illustration and settles back into its hover pose. (2026-12-16)
- Give every inline logo link the same Lift off motion and ↗ badge so the new-tab cue is consistent. Change the accents to match the mark, orange for Cloudflare and Silicon blue for Team of Silicons. (2026-12-16)
- Keep the card fan to the cards alone. Anil asked to remove the blue star so the cards carry the interaction. (2026-12-16)
- Keep the signed-out navbar sticky. On phones, keep the mark and as much of the wordmark as fits beside a three-bar menu. Create an account is primary. (2026-12-16)
- Match Silicon UI Tabs with a moving gray hover and blue text only for the current destination. Silicon Accounts stays neutral and links home. Keep personal guides out of the navbar. (2026-12-16)
- Send Pricing to `/pricing` for the one-sentence answer that Silicon Accounts is free to use. (2026-12-16)
- Keep the brand and account actions at opposite edges. Center the destinations and a separate GitHub icon together so the wider account controls don’t pull the links off center. (2026-12-16)
- Tighten spacing and type before moving links into the menu. Keep account actions in sight as long as they fit comfortably. (2026-12-16)
- Keep the Silicon Accounts mark and name bare. Use separate primary and secondary buttons for Create an account and Log in so the tab treatment belongs to the center links. (2026-12-16)
- Reduce the space above the navbar and fade scrolling text smoothly into white so it clears the controls without a hard edge. (2026-12-16)
- End the opening with the invitation to “discover interactions that honor each kind’s strengths.” (2026-12-16)
- Keep the two paragraphs first. Scrolling farther opens nested colored squares to reveal the illustration and “Extensible auth infra for human-agent collaboration”. Stopping holds the frame and scrolling back closes the squares. (2026-12-18)
- Use Duet in the portal. The coral hummingbird is drawn in dots and the blue one in squares, including their beaks. Sharing a fuchsia shows how a person and an agent can work together while keeping distinct identities. Anil chose subtle ASCII motion with a local pointer response and no stars. (2026-12-18)
- Keep Duet’s letters on their idle rhythm. Hover and touch tint a few nearby pixels and fade on release. The earlier burst of extra letters drew too much attention. (2026-12-18)
- Use Color exchange for Duet. Hover or touch gives the coral bird blue squares, the blue bird coral dots and the flower both. The earlier tint was hard to see. Trading colors keeps the letters on their idle rhythm. (2026-12-18)
- Keep the original scroll distance and start with a smaller squircle. The bands follow one smooth contour because scaling separate shapes made the corners look uneven. The portal covers the sticky navbar as it opens, then the controls return over the finished hero. (2026-12-19)
- Use [Pixel bloom](rounds/hero-reveals.jpg) to reveal Duet. The shared flower appears first, then dots and squares fill the birds out to their wingtips. This introduces both identities through the same marks they trade on hover and touch. The headline comes into focus in two parts, followed by the caption. (2026-12-19)
- Target 120 Hz for scrolling and Color exchange on a tight CPU and memory budget. Pre-render the bloom, blend the nearest two frames at the current scroll position and prepare the alphabet while the browser is idle. The slow lettering can run independently of the pointer. (2026-12-19)
- Keep the bloom sharp through the zoom, including at 6K. Light each mark in place on the finished illustration’s grid. A single vector stencil keeps the edges clean without storing a large image for every frame. (2026-12-19)
- Keep the portal’s eight blue-to-peach bands for the small mark and its transition. The print reference describes the size and placement of the mark. (2026-12-20)
- Use [Silk split](rounds/portal-choreography-1.jpg) on the signed-out home. The small squircle punctuates the last paragraph, then stretches into two ribbons that part at the shared flower. This keeps the focus on the writing until the reader scrolls into Duet. (2026-12-20)
