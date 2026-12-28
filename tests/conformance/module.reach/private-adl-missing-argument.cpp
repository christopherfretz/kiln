// [module.reach]/3, [over.match.viable]/2.3. Without a second overload
// the call needs a default that the importer cannot reach (WP-5941).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang uses the private default via ADL
//@ module: private_adl_default=Inputs/private-adl-default.cppm
//@ diag: 9:20 error "no matching function for call to 'only'"
import private_adl_default;
int use() { return only(n::S{1}, 0); }
