package vetbad

import "fmt"

func Bad() string { return fmt.Sprintf("%d", "not a number") }
