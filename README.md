# Arch Simulator

An open-source **system design simulator**. Draw a software architecture, send traffic through it, break parts of it, and see what gives way first.

![A ticket site under a rush of visitors: the database fills up, the app turns people away, and the result says that it breaks at the database.](docs/demo.gif)

- **Draw** with about 20 kinds of parts: load balancers, services, Kubernetes, databases, caches, message queues, DNS and other parts of distributed systems.
- **Run** it. Every request is simulated, and the result tells you in plain words what broke, when and why.
- **Test** it: load tests find how much traffic it can take, and failure drills find what brings it down.
- **Let your coding agent use it.** Claude Code and Codex can design and test architectures with it, over [MCP](#use-it-from-claude-code-or-codex).

It is a desktop app written in Rust, and it also runs in a browser. Your designs stay on your computer.

## Example: an Uber-style app on AWS

![A ride-hailing system on AWS with 19 parts. The result says that it holds, and lists each group of users.](docs/ride-hailing.png)

One big city, drawn with 19 parts such as Kubernetes (EKS), ElastiCache, DynamoDB, Kinesis, SNS and SQS. Drivers send 6,000 position updates a second, while riders check 300 prices and request 12 rides a second. On a normal evening it holds, and the location service is closest to its limit.

To try it, open [examples/ride-hailing.json](examples/ride-hailing.json) in the app, then raise the traffic or take a part down. The sizes are estimates, not Uber's own numbers, and this project has no connection to Uber or AWS.

## Install

Download the installer for Windows or Linux from [Releases](https://github.com/sekhar14/arch-simulator/releases/latest). On a Mac, build it yourself.

The installers are not signed yet, so Windows warns about them, and Smart App Control blocks them where it is on.

<details>
<summary>Build it yourself</summary>

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) and the [libraries Tauri lists](https://v2.tauri.app/start/prerequisites/) for your system. On Windows, install Rust and the libraries inside WSL and put `wsl` in front of the last line.

```
cd web && npm install && npm run build && cd ..
bash scripts/engine.sh app-run
```

To use it in a browser, you only need Node.js. Run this, then open http://localhost:5180:

```
cd web && npm install && npm run dev
```

</details>

## Use it from Claude Code or Codex

The installed app is also an MCP server. Add it once, with the line for your system:

```
# Windows (PowerShell)
claude mcp add --scope user arch-simulator -- "$env:LOCALAPPDATA\Arch Simulator\arch-simulator.exe" mcp

# Linux (.deb)
claude mcp add --scope user arch-simulator -- arch-simulator mcp
```

For Codex, start the line with `codex mcp add arch-simulator --` instead.

Then ask, for example: *"Design a URL shortener for 2,000 redirects a second with the arch-simulator tools. Find what breaks first, fix it, and save the design."* The agent draws the design, simulates it, finds its traffic limit, breaks each part in turn, and saves a file you can open in the app. All figures come from the simulator, and misspelled settings are refused instead of ignored.

### Practise system design

Your agent can also set you problems. Ask, for example: *"Set me a beginner system design problem with the arch-simulator tools."* It saves a design that breaks. You open it in the app, find out why, and repair it. When you save it and say you are done, the simulator checks whether your version meets the goal, and whether you did that without lowering the traffic. Ask for a hint if you are stuck.

## Use

Pick one under **File > Examples** (**Designs** in the browser), press **Run**, then change something and run it again.

The results are only as good as the numbers you type in. Use them to compare designs and find weak points, not to promise an exact figure in production.

## License

[MIT](LICENSE)
