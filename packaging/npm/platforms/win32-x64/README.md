# @kargobuild/kargo-win32-x64

The [Kargo](https://kargo.build/) binary for Windows on x86-64. Ships a single file,
`bin/kargo.exe`.

**Do not install this package directly.** It is an `optionalDependencies` entry
of [`@kargobuild/kargo`](https://www.npmjs.com/package/@kargobuild/kargo),
which npm selects for you by `os` and `cpu`, and which provides the `kargo`
command:

```sh
npm i -g @kargobuild/kargo
```

Dual-licensed under
[MIT](https://github.com/kargobuild/kargo/blob/main/LICENSE-MIT) or
[Apache-2.0](https://github.com/kargobuild/kargo/blob/main/LICENSE-APACHE), at
your option.
