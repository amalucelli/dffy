package plan

import (
	"log"
	"time"
)

// Follow reads the plans file again at every tick, until
// stop is closed. A file it can't use is only logged, and
// the plans stay as they were.
func (b *Book) Follow(every time.Duration, stop <-chan struct{}) {
	t := time.NewTicker(every)
	defer t.Stop()
	for {
		select {
		case <-stop:
			return
		case <-t.C:
			if err := b.Reload(); err != nil {
				log.Printf("kept the old plans: %v", err)
			}
		}
	}
}
