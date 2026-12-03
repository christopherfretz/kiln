//@ expect: compile-ok
//@ mem<=256
// Above the 256 MiB budget and within the cap including the stack allowance.
// fake-hog-mib: 288
int x;
