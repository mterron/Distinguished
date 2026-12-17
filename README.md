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


![Main window](https://github.com/user-attachments/assets/2397c5db-aa53-40a0-85e4-8f8082fed515)

![Search window](https://github.com/user-attachments/assets/aac59007-e665-48ae-a804-954d8e3b6e3f)


### TUI

![Main window](https://github.com/user-attachments/assets/96fc6540-624e-4cbe-b558-95c62e8b9645)

![Search window](https://github.com/user-attachments/assets/e517a441-1360-4cfe-b2bd-b1c03e83943a)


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
