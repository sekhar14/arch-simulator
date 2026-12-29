# Arch Simulator

An open-source **system design simulator**. Draw a software architecture, send traffic through it, break parts of it, and see what gives way first.

![A ticket site under a rush of visitors. The result says that it breaks at the database, and why.](docs/screenshot.png)

- **Draw** with about 20 kinds of parts: load balancers, services, Kubernetes, databases, caches, message queues, DNS and other parts of distributed systems.
- **Run** it. Every request is simulated, and the result tells you in plain words what broke, when and why.
- **Test** it: load tests find how much traffic it can take, and failure drills find what brings it down.

It is a desktop app written in Rust, and it also runs in a browser. Your designs stay on your computer.

## Install

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) and the [libraries Tauri lists](https://v2.tauri.app/start/prerequisites/) for your system.

```
cd web && npm install && npm run build && cd ..
bash scripts/engine.sh app-run
```

On Windows, install Rust and the libraries inside WSL and put `wsl` in front of the last line.

To use it in a browser instead, you only need Node.js. Run this, then open http://localhost:5180:

```
cd web && npm install && npm run dev
```

## Use

Pick one under **File > Examples** (**Designs** in the browser), press **Run**, then change something and run it again.

The results are only as good as the numbers you type in. Use them to compare designs and find weak points, not to promise an exact figure in production.

## License

[MIT](LICENSE)
