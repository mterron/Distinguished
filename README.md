# Distinguished
Read-only LDAP browser for macOS. The TUI *should* work on Linux and Windows too (never tried).

## Screenshots
![Main window](https://github.com/user-attachments/assets/3f6dc075-e467-4d41-b354-887381fb9931)

![Search window](https://github.com/user-attachments/assets/1c1f471c-d205-4186-96a9-e011496f0881)


![Main window (TUI)](https://github.com/user-attachments/assets/8d5fdd69-a78e-4273-a90e-321acc3accda)

![Search window (TUI)](https://github.com/user-attachments/assets/413d3a3e-2115-423b-815e-35e7dcd4370a)



## Why?
For a long time I kept a Windows VM just to use AD Explorer as I couldn't find a 
reasonable (non-Java based) LDAP client for macOS. I tried a couple of TUI ones
too but didn't really like them so I gave up and built this one last year. 
It is read-only as that's my use case, shouldn't be too hard to add LDIF export 
and other such things to make it RW.

## Features
* Saved connections
* Search
* Moderately efficient (hopefully)
* GUI and TUI

## Build
Requires macOS 15+, Xcode, and Rust.

```sh
./scripts/build-macos.sh
```

The build creates `build/Distinguished.app`. The TUI  is bundled at `Contents/MacOS/dn`.

## Test
Run the Rust and Swift test suites with:

```sh
./scripts/test.sh
```
