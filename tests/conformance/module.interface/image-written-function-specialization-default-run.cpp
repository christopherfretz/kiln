// WP-3996. The written specialization inherits the primary template's
// default in both a carried body and a call from the importer.
//@ std: c++20
//@ expect: run
//@ module: imges=Inputs/img-written-function-specialization.cppm

import imges;
int main() {
  return imges_ns::f(1) != 5 || imges_ns::carried_call() != 5;
}
