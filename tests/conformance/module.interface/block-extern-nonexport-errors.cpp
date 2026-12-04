// [module.interface]/2, /6 (WP-4397): a block-scope `extern` inside an
// exported function body does not export the entity it names; a later
// non-exported namespace-scope definition keeps module linkage and is not
// visible to importers.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_noexp=Inputs/block-extern-nonexport.cppm
//@ diag: 10:44 error "declaration of 'hidden_w' must be imported from module 'be_noexp' before it is required"
import be_noexp;
int main() { return ns::use_hidden() + ns::hidden_w; }
