# Dictionary Tools and Character Components

These two tabs are only in the desktop app (Windows, macOS, and Linux). For looking up words, see the [README](../README.md).

- [Dictionary Tools](#dictionary-tools)
  - [Editing a dictionary](#editing-a-dictionary)
  - [Making a new dictionary](#making-a-new-dictionary)
  - [Repairing a damaged dictionary](#repairing-a-damaged-dictionary)
  - [Downloading online pronunciations](#downloading-online-pronunciations)
  - [Other web addresses](#other-web-addresses)
  - [Making sounds smaller](#making-sounds-smaller)
- [Character Components](#character-components)

## Dictionary Tools

**Dictionary Tools** makes MDX and MDD files, takes existing ones apart so you can edit them, repairs damaged ones, saves a dictionary's online pronunciations on your computer, and makes sound files smaller.

<p align="center"><img src="../docs/screenshots/tools.png" width="720" alt="The Dictionary Tools tab"></p>

The page has two cards: **Open a dictionary file** on the left, where you choose a dictionary and a work folder, and **Build an archive** on the right, which makes the new file.

The tools never overwrite your files: choose a new name or an empty folder for the output. Files are made in MDict 2.0 format, which other MDict apps can read too.

### Editing a dictionary

1. In **Open a dictionary file**, choose the `.mdx` or `.mdd` file and a work folder, then **Extract to a project**.
   The project is a folder with the title, the About page, an icon if there is one, and the entries in `entries.txt` (for MDX) or the files under `resources/` (for MDD).
2. Edit the files in the project folder. The project opens in **Build an archive**, where you can also change the title, About page, icon, and options.
3. Choose **Build archive**. **Open project…** opens a project again later.

A dictionary with several MDD files (`Example.mdd`, `Example.1.mdd`, …): extract each one separately, and build them back with their original names into the same folder as the `.mdx`.

**Advanced settings** has the compression, block sizes, text encoding, index encryption, and other header options. A project keeps the settings of the file it came from where it can, and tells you when one has to change. Files in an MDD must be between 1 byte and 256 MB.

### Making a new dictionary

In **Build an archive**, choose **MDX** with a UTF-8 text file, or **MDD** with a folder of files (images, sounds, styles). In the text file, each entry is a headword on its own line, then its definition, then a line with `</>`:

```text
apple
<p>A fruit.</p>
</>
pear
<p>Another fruit.</p>
</>
```

### Repairing a damaged dictionary

Extract the damaged file to a project. Entries or resources that cannot be read are left out and listed in `damaged.txt`, and the page says how many. Resources with the same name as an earlier one apart from upper and lower case are left out too (only the first is ever used) and listed in `duplicates.txt`. Then choose **Build archive** to get a working dictionary without them. A file whose index is damaged cannot be extracted.

### Downloading online pronunciations

Some dictionaries do not contain their pronunciations: the sound buttons play them from the publisher's website. MDict-RT stays offline, so those buttons stay silent. Dictionary Tools can download the sounds once into an extra MDD file; put it next to the dictionary and they play offline.

1. In **Open a dictionary file**, choose the dictionary's `.mdx` file. When it uses a website, an **Online content** box appears. Its **Pronunciations** part says how many sounds and sound buttons there are, and the websites the dictionary names. Dictionaries that use no website do not show the box.
2. Choose a work folder, then **Download sounds**. For sound buttons whose script builds the address, it first shows **Finding the sounds** while it learns their addresses from the dictionary's own script, without going online. If that fails, the sounds written in the entries are still downloaded, and the message says why the buttons were left out. Then it downloads them. This is the only time Dictionary Tools connects to the internet, and it needs no setting. The sounds are collected in the work folder first, so a stopped or cancelled download continues where it left off when you start it again.
3. When the download is done, the sounds are saved as an extra MDD file in the work folder, in `Sample Dictionary-sounds`, such as `Sample Dictionary.1.mdd`. Dictionary Tools never writes into your dictionary folder: put the file next to the dictionary yourself. MDict-RT then plays the sound buttons from it.
4. Only MDict-RT plays sounds from that file for the website addresses. To hear them in other MDict apps too, press **Write changed copy**. It writes a copy of the dictionary, `Sample Dictionary.mdx`, next to the sounds file in the work folder, whose sound links point to the sounds file instead of the website. To use it, put it in place of the dictionary's MDX file (keep the original somewhere safe), with the sounds file next to it.

- The sounds are kept as the website has them, such as MP3 or WAV. WAV files are large: [make them smaller](#making-sounds-smaller) afterwards.
- A few sounds may no longer be on the website. They are listed in `missing.txt` in the work folder. Downloading again later retries any that failed because of a network problem.
- The changed copy changes the sound addresses written in the entries. Sound buttons whose script builds the address when pressed still play the downloaded sounds only in MDict-RT. The rare sound whose web address cannot be a file name (such as a server named `aux.example.org`) plays only from the changed copy.
- Large dictionaries have many sounds: one with a sound for every headword can have about 90,000 (about 2 GB), which takes a while; the download is kept slow enough not to overload the website. Afterwards you can [make them smaller](#making-sounds-smaller).
- To use the sounds on a phone, put the MDD file in your dictionary folder beside the dictionary: the phone app finds it the next time it starts. If the app keeps a copy of your folder, choose the folder again. In the web version, choose the MDD file along with the dictionary.
- The sounds belong to their publisher. Download them only for your own use.

### Other web addresses

The **Online content** box also lists the entries' other web addresses: links to web pages, and pictures, stylesheets, scripts, or fonts loaded from a website. For each one it says how many entries use it, names one of them, and suggests a fix:

- **Links to web pages** do nothing, because MDict-RT stays offline. The rest of the entry works, so there is nothing to fix.
- **Pictures, stylesheets, scripts, and fonts** do not load. To fix them, save the files into the dictionary: extract the dictionary and its `.mdd`, put the files in the project's resource folder, replace the web addresses in the source text with the file names, and build both again.

### Making sounds smaller

Pronunciations are often stored at a much higher quality than spoken words need. **Make sounds smaller** encodes them again as MP3 at a lower bitrate, keeping stereo sounds stereo and mono sounds mono. This can make an `.mdd` full of sounds several times smaller. For example, 90,000 sounds at 160 kbps shrink from about 2 GB to about 600 MB at 48 kbps.

1. In **Open a dictionary file**, choose the `.mdd` file and a work folder. When the file has MP3 or WAV sounds, a **Make sounds smaller** box appears.
2. Choose the quality: **Smallest file** (32 kbps), **Small file** (48 kbps, the default), or **Clearer sound** (64 kbps). Then choose **Make sounds smaller**.
3. The new file is made in a folder named after it in the work folder, such as `Sample Dictionary.1-smaller`. Your file is not changed.
4. To use the new file, close MDict-RT, replace the dictionary's `.mdd` with it, and open MDict-RT again.

- A stereo sound shares the bitrate between its two channels, so for stereo sounds choose 48 or 64 kbps.
- Silence at the end of a sound is cut off, keeping a tenth of a second after the last sound, so the sounds play back to back without gaps. Sounds that are silent all the way through are kept.
- Sounds that are already small, or that cannot be read, are kept as they are. Other files in the `.mdd`, such as pictures and styles, are copied unchanged.
- While it works, the work folder needs room for the sounds taken out of the file plus the new file. That space is freed when it is done.
- It uses all of the computer's processor cores, and takes a few minutes for tens of thousands of sounds.

Supported: sounds written in the entries as web addresses (for example `sound://https://…/word.mp3`), and sound buttons whose script builds the address from the word. To find those addresses, **Download sounds** first runs the dictionary's own script for each sound button, in a hidden page that cannot connect anywhere, and notes the address the script asks for. Nothing about a dictionary or website is built into MDict-RT or kept for later: each download works it out again from the dictionary.

## Character Components

**Character Components** helps you find a Chinese character that you cannot type because you do not know how it is pronounced. Every Chinese character is built from smaller parts (components), such as 氵 (water) or 木 (tree), and these are usually easy to recognise even when the whole character is not.

1. Pick the parts you can see from the keyboard at the bottom (choose a group from the list on the left), or type them in the search box and press Enter.
2. The characters that contain all of those parts are listed. Each part you add narrows the list; ⌫ removes the last one.
3. Hover over a character to see its parts. Choose it to put it in the search box, where you can copy it and look it up in the Dictionary tab.

- The button with four squares, beside ⌫ in the search bar, splits each character in the search box into the parts it is made of, such as 明 into 日 and 月; click it again to go a step further. Use it on a character you have to find others that share its parts. If nothing can be split further, it says so.
- Choosing a character also lists the characters built on it, so you can keep going to a more complex one.
- **Include variants** also matches the different shapes a part can have, such as 氵 for 水.
- **Unicode blocks** chooses which parts of Unicode are searched; the rarer blocks hold old and uncommon characters. The coloured line under each character shows its block.
- Characters and parts that no font on your computer has are left out, instead of showing as empty boxes; the count says how many were left out when the list is not cut short. On macOS this check does not work, so some boxes can still appear. Installing a font with the rarer blocks, such as BabelStone Han or HanaMin, shows more of them; the FSung (全宋体) fonts also show the table's own components that no other font has.

For example, picking 女 and 子 finds 好 (good). You do not need this tab if your dictionaries are not Chinese.
