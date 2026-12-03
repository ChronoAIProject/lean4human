import Std

def wishpool_target_prop : Prop :=
  ∀ xs : List Nat, (xs.mergeSort).length = xs.length
