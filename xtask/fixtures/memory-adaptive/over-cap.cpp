//@ expect: compile-ok
//@ mem<=256
// A 480 MiB allocation exceeds the Linux budget plus the adaptive stack.
// fake-hog-mib: 480
int x;
