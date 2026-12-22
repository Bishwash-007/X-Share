package dev.xshare.core

import org.junit.Assert.assertEquals
import org.junit.Test

class SaveFolderTest {
  private fun free(taken: Set<String>, wanted: String) = SaveFolder.freeName(taken, wanted)

  @Test fun keepsAnUnusedName() = assertEquals("a.txt", free(setOf("b.txt"), "a.txt"))

  @Test fun numbersATakenName() = assertEquals("a (1).txt", free(setOf("a.txt"), "a.txt"))

  @Test fun skipsNumbersAlreadyUsed() =
    assertEquals("a (2).txt", free(setOf("a.txt", "a (1).txt"), "a.txt"))

  @Test fun fillsTheSmallestGap() =
    assertEquals("a (1).txt", free(setOf("a.txt", "a (2).txt"), "a.txt"))

  @Test fun nameWithoutExtension() = assertEquals("notes (1)", free(setOf("notes"), "notes"))

  @Test fun splitsAtTheLastDot() =
    assertEquals("archive.tar (1).gz", free(setOf("archive.tar.gz"), "archive.tar.gz"))

  @Test fun leadingDotIsPartOfTheName() =
    assertEquals(".env (1)", free(setOf(".env"), ".env"))
}
