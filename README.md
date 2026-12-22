# Distinguished
Read-only LDAP browser for macOS. The TUI *should* work on Linux and Windows too (never tried).

## Screenshots
![Main window](https://github.com/user-attachments/assets/97fc4cf2-a0db-4fde-8364-27b46007d1d4)


![Search window](hhttps://github.com/user-attachments/assets/87dfc6f8-b65c-4120-b46c-f74ab416ddd2)



![Main window (TUI)](https://github.com/user-attachments/assets/6135f019-e533-4109-9a4f-90ba92ce31f8)

![Search window (TUI)](https://github.com/user-attachments/assets/8655d1ed-2793-4752-b9da-99f087eefed4)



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
