# CS50x Final Project and Authorship Plan

## 1. Course compatibility

CS50x's official final-project page permits projects in any programming language(s) and allows development outside the CS50 Codespace. A Rust/Tauri desktop application is within that general flexibility, but the student remains responsible for meeting current submission instructions and explaining the project.

Official page: <https://cs50.harvard.edu/x/project/>

## 2. Required submission items

The current CS50x 2026 project page specifies:

1. A video no longer than 3 minutes that begins with the required identity/project information and demonstrates the project.
2. A `README.md` in the project folder, including project title, video URL, and a detailed description.
3. Submission of the project source/files using the official instructions, currently including `submit50 cs50/problems/2026/x/project`.
4. Checking the gradebook after submission as instructed by CS50.

The page lists the overall deadline as `2027-06-30T23:59:00+00:00` (UTC); verify the official page again near submission because course instructions can change.

## 3. AI use and academic integrity

The official CS50x final-project page permits AI tools for the final project, with the requirement that the essence of the work remains the student's own and that AI use be cited in code comments. The student must understand and explain the implementation. This is not permission to submit an opaque codebase the student cannot defend.

Required practices:

- Keep a lightweight AI assistance log: tool, date, task, relevant output, what was accepted/modified/rejected, and tests performed.
- Add accurate code comments to substantially AI-generated code, following current CS50 instructions.
- Do not falsely claim that code was hand-written if it was generated.
- Do not fabricate the student's debugging experience, design choices, or challenge narrative.
- For every major function, be able to explain its input, output, failure modes, and tests.
- Review dependency licenses and external code sources as for any other contribution.

## 4. README content checklist

The root `README.md` should eventually document:

- project title, author, and concise purpose;
- video demo URL;
- who the tool is for and what problem it addresses;
- supported formats and exact limitations;
- required OS/toolchain and tested platforms;
- installation/build steps with exact commands;
- how to run the application;
- one end-to-end walkthrough;
- how reports and local data are stored/deleted;
- security and privacy limits;
- major files/modules and their purpose;
- design trade-offs and unsupported features;
- test commands and verified test status;
- AI assistance disclosure as appropriate.

Do not claim Windows or macOS support unless that platform was actually tested, or clearly label it as untested.

## 5. Suggested video sequence (under 3 minutes)

- **0:00–0:15:** required title/author/username/location/date information as prescribed by the current course page.
- **0:15–0:35:** explain the concrete problem: important workbooks can contain dependencies nobody has documented.
- **0:35–1:10:** create a project and scan a synthetic folder.
- **1:10–1:45:** open a finding, inspect evidence/limitations, and show a dependency view.
- **1:45–2:20:** export and open the HTML report; show unsupported/failed files are explicitly disclosed.
- **2:20–2:45:** briefly explain Rust/Tauri architecture, local-first behavior, and static-only inspection.
- **2:45–2:55:** demonstrate tests or summarize the key engineering choice.

The sequence is a planning aid, not a script to claim features that have not been implemented.

## 6. `DESIGN.md`

If the course submission or the student chooses to provide a design document, base it on the actual final code. Include system architecture, important files/functions, at least three real design choices with alternatives/trade-offs, a real debugging challenge, future improvements, and an accurate AI disclosure. Do not fill these sections with invented experiences.

## 7. Evidence and screenshots

Use synthetic fixtures to keep the public demo safe. Confirm that report exports contain no customer filenames, private paths, VBA source, formula strings, connection credentials, or proprietary workbook data. Capture screenshots from the finished build only; do not present mock UI as the actual product.
