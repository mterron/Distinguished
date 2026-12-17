# Distinguished
Read-only LDAP browser for macOS.

## Why?
For a long time I kept a Windows VM just to use AD Explorer as I couldn't find a 
reasonable (non-Java based) LDAP client for macOS. I tried a couple of TUI ones
too but didn't really like them so I gave up and built this one last year. 
It is read-only as that's my use case, shouldn't be too hard to add LDIF export 
and other such things to make it RW.

## Screenshots
### GUI

![Main window](https://github.com/user-attachments/assets/1a346a4d-0773-473c-9903-f851c5812de7)

![Search window](https://github.com/user-attachments/assets/8580640b-2c45-45d1-86e5-e1b4d1ff132c)


### TUI

![Main window](https://github.com/user-attachments/assets/9c30d97e-284b-4977-bf3b-08dfcf699ccb)

![Search window](https://github.com/user-attachments/assets/2a6c6f27-bdb0-48fd-b66e-ea48baf13acc)


## Features
* Saved connections
* Search
* Moderately efficient hopefully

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
